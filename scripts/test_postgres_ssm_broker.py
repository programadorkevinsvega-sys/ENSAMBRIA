from __future__ import annotations

import importlib.util
import json
import os
import socket
import tempfile
import threading
import unittest
from contextlib import contextmanager
from pathlib import Path
from unittest import mock


REPOSITORY_ROOT = Path(__file__).resolve().parents[1]
BROKER_PATH = REPOSITORY_ROOT / "backend/core/deployment/ensambria-postgres-ssm.py"
SOCKET_UNIT_PATH = REPOSITORY_ROOT / "backend/core/deployment/ensambria-postgres-ssm.socket"
SERVICE_UNIT_PATH = REPOSITORY_ROOT / "backend/core/deployment/ensambria-postgres-ssm@.service"

SPEC = importlib.util.spec_from_file_location("ensambria_postgres_ssm", BROKER_PATH)
if SPEC is None or SPEC.loader is None:
    raise RuntimeError("could not load the PostgreSQL SSM broker module")
BROKER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(BROKER)


@contextmanager
def mapped_descriptor_three(source_fd: int):
    """Temporarily map source_fd to systemd's descriptor 3, preserving any old fd 3."""
    previous_fd = None
    if source_fd != BROKER.SD_LISTEN_FDS_START:
        try:
            previous_fd = os.dup(BROKER.SD_LISTEN_FDS_START)
        except OSError:
            previous_fd = None
        os.dup2(source_fd, BROKER.SD_LISTEN_FDS_START)

    try:
        yield
    finally:
        if source_fd == BROKER.SD_LISTEN_FDS_START:
            try:
                os.close(BROKER.SD_LISTEN_FDS_START)
            except OSError:
                pass
        elif previous_fd is not None:
            os.dup2(previous_fd, BROKER.SD_LISTEN_FDS_START)
            os.close(previous_fd)
        else:
            try:
                os.close(BROKER.SD_LISTEN_FDS_START)
            except OSError:
                pass


class PostgresSsmSocketActivationTests(unittest.TestCase):
    def test_accept_yes_connection_is_served_directly_and_closed(self):
        server, client = socket.socketpair()
        server_fd = server.detach()
        client.settimeout(3)
        results: list[int] = []
        errors: list[BaseException] = []
        response_document = {
            "username": "core_identity_auth_runtime",
            "password": "test-only-secret",
            "database": "ensambria",
            "host": "postgres.internal",
            "port": 5432,
            "sslmode": "verify-full",
        }

        def run_broker() -> None:
            try:
                results.append(BROKER.main_server())
            except BaseException as error:  # Preserve worker-thread failures for the assertion.
                errors.append(error)

        try:
            with mapped_descriptor_three(server_fd):
                with mock.patch.dict(
                    os.environ,
                    {"LISTEN_PID": str(os.getpid()), "LISTEN_FDS": "1"},
                    clear=False,
                ):
                    with (
                        mock.patch.object(
                            BROKER, "caller_name_from_uid", return_value="ensambria-core"
                        ),
                        mock.patch.object(
                            BROKER,
                            "handle_request",
                            return_value=json.dumps(response_document),
                        ) as handle_request,
                    ):
                        worker = threading.Thread(target=run_broker)
                        worker.start()
                        client.sendall(b"role staging core_identity_auth_runtime\n")

                        response = bytearray()
                        while b"\n" not in response:
                            chunk = client.recv(4096)
                            if not chunk:
                                break
                            response.extend(chunk)

                        worker.join(timeout=3)
                        self.assertFalse(worker.is_alive(), "broker did not finish one request")
                        self.assertEqual(results, [0])
                        self.assertEqual(errors, [])
                        self.assertEqual(json.loads(response), response_document)
                        handle_request.assert_called_once_with(
                            "ensambria-core",
                            "role",
                            "staging",
                            "core_identity_auth_runtime",
                        )
        finally:
            client.close()
            try:
                os.close(server_fd)
            except OSError:
                pass

    def test_rejects_a_listening_socket_instead_of_an_accepted_connection(self):
        with tempfile.TemporaryDirectory() as directory:
            socket_path = str(Path(directory) / "broker.sock")
            listener = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
            listener.bind(socket_path)
            listener.listen(1)
            listener_fd = listener.detach()

            try:
                with mapped_descriptor_three(listener_fd):
                    with mock.patch.dict(
                        os.environ,
                        {"LISTEN_PID": str(os.getpid()), "LISTEN_FDS": "1"},
                        clear=False,
                    ):
                        with self.assertRaisesRegex(
                            BROKER.BrokerError, "requires Accept=yes"
                        ):
                            BROKER.systemd_accepted_connection()
            finally:
                try:
                    os.close(listener_fd)
                except OSError:
                    pass

    def test_rejects_activation_metadata_for_another_process(self):
        with mock.patch.dict(
            os.environ,
            {"LISTEN_PID": str(os.getpid() + 1), "LISTEN_FDS": "1"},
            clear=False,
        ):
            with self.assertRaisesRegex(BROKER.BrokerError, "PID does not match"):
                BROKER.systemd_accepted_connection()

    def test_rejects_more_than_one_passed_descriptor(self):
        with mock.patch.dict(
            os.environ,
            {"LISTEN_PID": str(os.getpid()), "LISTEN_FDS": "2"},
            clear=False,
        ):
            with self.assertRaisesRegex(BROKER.BrokerError, "exactly one"):
                BROKER.systemd_accepted_connection()

    def test_deployment_client_waits_for_both_bounded_aws_reads(self):
        deployment_script = (
            REPOSITORY_ROOT / "backend/core/deployment/deploy-staging.sh"
        ).read_text(encoding="utf-8")
        self.assertIn("sock.settimeout(50)", deployment_script)

    def test_deployment_diagnostics_accept_sanitized_broker_failures(self):
        deployment_script = (
            REPOSITORY_ROOT / "backend/core/deployment/deploy-staging.sh"
        ).read_text(encoding="utf-8")
        self.assertIn(
            '"aws.ssm.postgres_broker.failed"',
            deployment_script,
        )
        self.assertIn(
            'fields.get("event") not in migration_failure_events',
            deployment_script,
        )

    def test_socket_and_template_service_use_per_connection_activation(self):
        socket_unit = SOCKET_UNIT_PATH.read_text(encoding="utf-8")
        service_unit = SERVICE_UNIT_PATH.read_text(encoding="utf-8")

        self.assertIn("Accept=yes", socket_unit)
        self.assertIn("ListenStream=/run/ensambria-postgres-ssm.sock", socket_unit)
        self.assertIn("ExecStart=/usr/local/sbin/ensambria-postgres-ssm", service_unit)
        unit_section = service_unit.split("[Service]", 1)[0]
        service_section = service_unit.split("[Service]", 1)[1]
        self.assertIn("CollectMode=inactive-or-failed", unit_section)
        self.assertNotIn("CollectMode=", service_section)


if __name__ == "__main__":
    unittest.main()
