#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""Local SQLite + HTTP unit tests for server/run_logs.py (no network deps)."""

import http.client
import json
import os
import socket
import sqlite3
import sys
import tempfile
import threading
import time
import unittest
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
if ROOT not in sys.path:
    sys.path.insert(0, ROOT)

import run_logs  # noqa: E402

ADMIN_TOKEN = "test-admin-token"


class RunLogsTestHandler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    db_path = None

    def log_message(self, fmt, *args):
        return

    def _json(self, status, obj):
        body = json.dumps(obj, ensure_ascii=False).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.send_header("Cache-Control", "no-store")
        self.send_header("Connection", "close")
        self.end_headers()
        self.wfile.write(body)
        self.close_connection = True

    def do_POST(self):
        conn = run_logs.connect_db(self.db_path)
        try:
            path = urlparse(self.path).path
            if not run_logs.handle_http_post(self, path, conn):
                self._json(404, {"code": 404, "message": "not found", "data": None})
        finally:
            conn.close()

    def do_GET(self):
        conn = run_logs.connect_db(self.db_path)
        try:
            path = urlparse(self.path).path
            if not run_logs.handle_http_get(self, path, conn):
                self._json(404, {"code": 404, "message": "not found", "data": None})
        finally:
            conn.close()


def sample_payload(
    run_id="11111111-2222-4333-8444-555555555555",
    app_version="2.0.1",
    platform="windows",
    exchange_id="10",
    success_count=1,
    breaker_reason=None,
    cancelled_by_caller=False,
    schema_version=1,
    client_id="abcdef1234567890abcdef1234567890",
):
    return {
        "schema_version": schema_version,
        "run_id": run_id,
        "app_version": app_version,
        "platform": platform,
        "started_at": "2027-01-02T04:00:00.000Z",
        "started_at_unix_ms": 1798862400000,
        "finished_at": "2027-01-02T04:00:10.000Z",
        "finished_at_unix_ms": 1798862410000,
        "target_server_time": "2027-01-02T12:00:00.000+08:00",
        "target_server_time_unix_ms": 1798862400000,
        "client_id": client_id,
        "config": {
            "exchange_id": exchange_id,
            "run_count": 10,
            "interval_ms": 100,
            "wave_mode": "optimized",
        },
        "clock": {
            "source": "json_milliseconds",
            "offset_ms": 12.5,
            "min_rtt_ms": 45.5,
            "confidence_ms": 23.75,
            "probe_success_count": 4,
        },
        "connection": {"prewarm_success": True, "prewarm_error": None},
        "summary": {
            "planned_shots": 10,
            "sent_shots": 8,
            "cancelled_shots": 2,
            "success_count": success_count,
            "breaker_reason": breaker_reason,
            "cancelled_by_caller": cancelled_by_caller,
        },
        "shots": [
            {
                "shot_index": 0,
                "planned_launch_unix_ms": 1798862400000,
                "actual_launch_unix_ms": 1798862400002,
                "estimated_server_arrival_unix_ms": 1798862400030,
                "rtt_ms": 45.5,
                "response_date": "Sat, 02 Jan 2027 04:00:00 GMT",
                "business_code": "0",
                "business_msg": "兑换成功",
                "outcome": {"kind": "success"},
                "circuit_breaker_tripped": True,
                "error": None,
            }
        ],
        "events": [
            {
                "timestamp": "2027-01-02T04:00:00.000Z",
                "timestamp_unix_ms": 1798862400000,
                "level": "info",
                "type": "clock_sync",
                "message": "主校准完成",
            }
        ],
    }


class RunLogsServerTests(unittest.TestCase):
    def setUp(self):
        self.tempdir = tempfile.TemporaryDirectory()
        self.db_path = os.path.join(self.tempdir.name, "stats.db")
        run_logs.init_db(self.db_path)
        self.old_token = os.environ.get("RUN_LOGS_ADMIN_TOKEN")
        self.old_stats_token = os.environ.get("STATS_ADMIN_TOKEN")
        os.environ["RUN_LOGS_ADMIN_TOKEN"] = ADMIN_TOKEN
        os.environ.pop("STATS_ADMIN_TOKEN", None)
        handler = type(
            "BoundRunLogsHandler",
            (RunLogsTestHandler,),
            {"db_path": self.db_path},
        )
        self.server = ThreadingHTTPServer(("127.0.0.1", 0), handler)
        self.server.daemon_threads = True
        self.port = self.server.server_address[1]
        self.thread = threading.Thread(target=self.server.serve_forever, daemon=True)
        self.thread.start()

    def tearDown(self):
        self.server.shutdown()
        self.server.server_close()
        self.thread.join(timeout=3)
        if self.old_token is None:
            os.environ.pop("RUN_LOGS_ADMIN_TOKEN", None)
        else:
            os.environ["RUN_LOGS_ADMIN_TOKEN"] = self.old_token
        if self.old_stats_token is None:
            os.environ.pop("STATS_ADMIN_TOKEN", None)
        else:
            os.environ["STATS_ADMIN_TOKEN"] = self.old_stats_token
        self.tempdir.cleanup()

    # ---- helpers ----
    def request(self, method, path, body=None, headers=None):
        conn = http.client.HTTPConnection("127.0.0.1", self.port, timeout=5)
        try:
            hdrs = dict(headers or {})
            if isinstance(body, (dict, list)):
                body = json.dumps(body, ensure_ascii=False).encode("utf-8")
                hdrs.setdefault("Content-Type", "application/json")
            conn.request(method, path, body=body, headers=hdrs)
            resp = conn.getresponse()
            raw = resp.read()
            parsed = None
            try:
                parsed = json.loads(raw.decode("utf-8"))
            except Exception:
                parsed = None
            return resp.status, parsed, raw, dict(resp.getheaders())
        finally:
            conn.close()

    def admin_headers(self, token=ADMIN_TOKEN):
        return {"X-Admin-Token": token} if token else {}

    def db_rows(self, sql, args=()):
        conn = sqlite3.connect(self.db_path)
        conn.row_factory = sqlite3.Row
        try:
            return conn.execute(sql, args).fetchall()
        finally:
            conn.close()

    # ---- upload tests ----
    def test_upload_persists_payload_and_returns_upload_id(self):
        payload = sample_payload()
        status, body, _, _ = self.request("POST", "/api/v1/run-logs", payload)
        self.assertEqual(status, 200)
        self.assertEqual(body["code"], 0)
        self.assertEqual(body["message"], "success")
        data = body["data"]
        self.assertEqual(data["run_id"], payload["run_id"])
        self.assertTrue(data["upload_id"].startswith("ul-"))
        self.assertTrue(data["uploaded_at"].endswith("Z"))

        rows = self.db_rows("SELECT * FROM run_logs")
        self.assertEqual(len(rows), 1)
        row = rows[0]
        self.assertEqual(row["run_id"], payload["run_id"])
        self.assertEqual(row["upload_id"], data["upload_id"])
        self.assertEqual(row["app_version"], "2.0.1")
        self.assertEqual(row["platform"], "windows")
        self.assertEqual(row["exchange_id"], "10")
        self.assertEqual(row["result"], "success")
        self.assertEqual(row["success_count"], 1)
        self.assertEqual(row["shots_count"], 1)
        self.assertEqual(row["schema_version"], 1)
        stored = json.loads(row["payload"])
        self.assertEqual(stored["run_id"], payload["run_id"])
        self.assertEqual(stored["clock"]["source"], "json_milliseconds")
        self.assertEqual(len(stored["shots"]), 1)

        # Admin detail returns the full original structured payload.
        status, detail, _, _ = self.request(
            "GET", "/api/v1/run-logs/" + payload["run_id"], headers=self.admin_headers()
        )
        self.assertEqual(status, 200)
        self.assertEqual(detail["code"], 0)
        self.assertEqual(detail["data"]["payload"]["run_id"], payload["run_id"])
        self.assertEqual(detail["data"]["upload_id"], data["upload_id"])

    def test_duplicate_run_id_is_idempotent_and_unchanged(self):
        payload = sample_payload()
        status1, body1, _, _ = self.request("POST", "/api/v1/run-logs", payload)
        self.assertEqual(status1, 200)
        changed = sample_payload(success_count=0, app_version="9.9.9")
        status2, body2, _, _ = self.request("POST", "/api/v1/run-logs", changed)
        self.assertEqual(status2, 200)
        self.assertEqual(body2["code"], 0)
        self.assertEqual(body2["data"]["upload_id"], body1["data"]["upload_id"])
        self.assertEqual(body2["data"]["uploaded_at"], body1["data"]["uploaded_at"])
        rows = self.db_rows("SELECT COUNT(*) AS c FROM run_logs")
        self.assertEqual(rows[0]["c"], 1)
        row = self.db_rows("SELECT * FROM run_logs WHERE run_id = ?", (payload["run_id"],))[0]
        self.assertEqual(row["app_version"], "2.0.1")
        self.assertEqual(row["result"], "success")
        stored = json.loads(row["payload"])
        self.assertEqual(stored["app_version"], "2.0.1")
        self.assertEqual(stored["summary"]["success_count"], 1)

    def test_invalid_json_and_validation_errors(self):
        status, body, _, _ = self.request(
            "POST", "/api/v1/run-logs", body=b"{bad json", headers={"Content-Type": "application/json"}
        )
        self.assertEqual(status, 400)
        self.assertNotEqual(body["code"], 0)

        status, body, _, _ = self.request(
            "POST", "/api/v1/run-logs", body=b"[1,2,3]", headers={"Content-Type": "application/json"}
        )
        self.assertEqual(status, 400)
        self.assertNotEqual(body["code"], 0)

        status, body, _, _ = self.request("POST", "/api/v1/run-logs", body=b"")
        self.assertEqual(status, 400)

        payload = sample_payload()
        payload.pop("run_id")
        status, body, _, _ = self.request("POST", "/api/v1/run-logs", payload)
        self.assertEqual(status, 400)
        self.assertIn("run_id", body["message"])

        for bad_version in (0, -1, 101, "1", True):
            payload = sample_payload(run_id="bad-version-run", schema_version=bad_version)
            status, body, _, _ = self.request("POST", "/api/v1/run-logs", payload)
            self.assertEqual(status, 400, "schema_version %r" % (bad_version,))
        self.assertEqual(self.db_rows("SELECT COUNT(*) AS c FROM run_logs")[0]["c"], 0)

        # schema_version 1 and 2 are accepted and preserved for forward compatibility.
        for version, run_id in ((1, "schema-v1-run"), (2, "schema-v2-run")):
            payload = sample_payload(run_id=run_id, schema_version=version)
            status, body, _, _ = self.request("POST", "/api/v1/run-logs", payload)
            self.assertEqual(status, 200)
        rows = self.db_rows("SELECT run_id, schema_version FROM run_logs ORDER BY run_id")
        self.assertEqual([(r["run_id"], r["schema_version"]) for r in rows], [("schema-v1-run", 1), ("schema-v2-run", 2)])

    def test_oversize_request_rejected(self):
        body = b'{"x":"' + b"a" * (512 * 1024) + b'"}'
        status, parsed, _, _ = self.request(
            "POST", "/api/v1/run-logs", body=body, headers={"Content-Type": "application/json"}
        )
        self.assertEqual(status, 413)
        self.assertNotEqual(parsed["code"], 0)

        # Header-only raw request: server must reject before reading the body.
        sock = socket.create_connection(("127.0.0.1", self.port), timeout=5)
        try:
            sock.sendall(
                b"POST /api/v1/run-logs HTTP/1.1\r\n"
                b"Host: 127.0.0.1\r\n"
                b"Content-Type: application/json\r\n"
                b"Content-Length: 9999999\r\n\r\n"
            )
            raw = b""
            while b"\r\n\r\n" not in raw:
                chunk = sock.recv(4096)
                if not chunk:
                    break
                raw += chunk
            self.assertIn(b"413", raw.split(b"\r\n")[0])
        finally:
            sock.close()
        self.assertEqual(self.db_rows("SELECT COUNT(*) AS c FROM run_logs")[0]["c"], 0)

    def test_upload_result_classification(self):
        cases = [
            ("result-success", dict(success_count=1), "success"),
            ("result-breaker", dict(success_count=0, breaker_reason="risk_controlled"), "breaker"),
            ("result-cancel", dict(success_count=0, cancelled_by_caller=True), "cancelled"),
            ("result-failed", dict(success_count=0), "failed"),
        ]
        for run_id, kwargs, expected in cases:
            status, _, _, _ = self.request(
                "POST", "/api/v1/run-logs", sample_payload(run_id=run_id, **kwargs)
            )
            self.assertEqual(status, 200)
            row = self.db_rows("SELECT result FROM run_logs WHERE run_id = ?", (run_id,))[0]
            self.assertEqual(row["result"], expected)

    # ---- admin auth/query tests ----
    def test_unauthorized_admin_query_is_rejected(self):
        payload = sample_payload()
        self.request("POST", "/api/v1/run-logs", payload)

        status, body, _, _ = self.request("GET", "/api/v1/run-logs")
        self.assertEqual(status, 401)
        self.assertNotEqual(body["code"], 0)

        status, _, _, _ = self.request(
            "GET", "/api/v1/run-logs", headers={"X-Admin-Token": "wrong-token"}
        )
        self.assertEqual(status, 401)

        status, _, _, _ = self.request(
            "GET", "/api/v1/run-logs/" + payload["run_id"]
        )
        self.assertEqual(status, 401)

        status, _, _, _ = self.request(
            "GET", "/api/v1/run-logs/" + payload["run_id"] + "/download"
        )
        self.assertEqual(status, 401)

        # No token configured at all => still deny (never anonymous).
        os.environ.pop("RUN_LOGS_ADMIN_TOKEN", None)
        os.environ.pop("STATS_ADMIN_TOKEN", None)
        status, body, _, _ = self.request(
            "GET", "/api/v1/run-logs", headers={"X-Admin-Token": "anything"}
        )
        self.assertEqual(status, 401)
        self.assertIn("not configured", body["message"])

        # Authorization: Bearer also accepted when configured.
        os.environ["RUN_LOGS_ADMIN_TOKEN"] = ADMIN_TOKEN
        status, body, _, _ = self.request(
            "GET", "/api/v1/run-logs", headers={"Authorization": "Bearer " + ADMIN_TOKEN}
        )
        self.assertEqual(status, 200)
        self.assertEqual(body["data"]["total"], 1)

    def test_admin_pagination_filters_and_download(self):
        # Seed rows via the module with fixed timestamps (Shanghai local 2027-01-01/02).
        conn = run_logs.connect_db(self.db_path)
        try:
            seeds = [
                # ts, run_id, app_version, exchange_id, kwargs, platform, expected result
                (1767225600.0, "run-a0001", "2.0.1", "9", dict(success_count=1), "windows", "success"),
                (1767225700.0, "run-a0002", "2.0.1", "10", dict(success_count=0, breaker_reason="risk_controlled"), "android", "breaker"),
                (1767312000.0, "run-b0001", "2.0.2", "10", dict(success_count=0, cancelled_by_caller=True), "windows", "cancelled"),
                (1767312100.0, "run-b0002", "2.0.1", "11", dict(success_count=0), "android", "failed"),
                (1767312200.0, "run-b0003", "2.0.2", "9", dict(success_count=1), "windows", "success"),
            ]
            for ts, run_id, app_version, exchange_id, kwargs, platform, _ in seeds:
                payload = sample_payload(
                    run_id=run_id,
                    app_version=app_version,
                    exchange_id=exchange_id,
                    platform=platform,
                    **kwargs,
                )
                run_logs.upload_run_log_payload(conn, payload, now=ts)
        finally:
            conn.close()

        # Default pagination: newest first, page_size=20.
        status, body, _, _ = self.request("GET", "/api/v1/run-logs", headers=self.admin_headers())
        self.assertEqual(status, 200)
        data = body["data"]
        self.assertEqual(data["total"], 5)
        self.assertEqual(data["page"], 1)
        self.assertEqual(data["page_size"], 20)
        self.assertEqual(data["total_pages"], 1)
        self.assertEqual(
            [item["run_id"] for item in data["items"]],
            ["run-b0003", "run-b0002", "run-b0001", "run-a0002", "run-a0001"],
        )

        # Pagination.
        status, body, _, _ = self.request(
            "GET", "/api/v1/run-logs?page=1&page_size=2", headers=self.admin_headers()
        )
        data = body["data"]
        self.assertEqual(data["total_pages"], 3)
        self.assertEqual([i["run_id"] for i in data["items"]], ["run-b0003", "run-b0002"])
        status, body, _, _ = self.request(
            "GET", "/api/v1/run-logs?page=3&page_size=2", headers=self.admin_headers()
        )
        data = body["data"]
        self.assertEqual([i["run_id"] for i in data["items"]], ["run-a0001"])

        # Filters: app_version, exchange_id, result, platform.
        status, body, _, _ = self.request(
            "GET", "/api/v1/run-logs?app_version=2.0.2",
            headers=self.admin_headers(),
        )
        self.assertEqual([i["run_id"] for i in body["data"]["items"]], ["run-b0003", "run-b0001"])

        status, body, _, _ = self.request(
            "GET", "/api/v1/run-logs?exchange_id=10&result=cancelled",
            headers=self.admin_headers(),
        )
        self.assertEqual([i["run_id"] for i in body["data"]["items"]], ["run-b0001"])

        status, body, _, _ = self.request(
            "GET", "/api/v1/run-logs?result=breaker", headers=self.admin_headers()
        )
        self.assertEqual([i["run_id"] for i in body["data"]["items"]], ["run-a0002"])

        status, body, _, _ = self.request(
            "GET", "/api/v1/run-logs?platform=android", headers=self.admin_headers()
        )
        self.assertEqual([i["run_id"] for i in body["data"]["items"]], ["run-b0002", "run-a0002"])

        # Upload-date filter uses server-local date of created_at.
        day = time.strftime("%Y-%m-%d", time.localtime(1767312000.0))
        other_day = time.strftime("%Y-%m-%d", time.localtime(1767225600.0))
        expected_ids = [
            rid for ts, rid, *_ in seeds if time.strftime("%Y-%m-%d", time.localtime(ts)) == day
        ]
        status, body, _, _ = self.request(
            "GET", "/api/v1/run-logs?upload_date=" + day, headers=self.admin_headers()
        )
        self.assertEqual(status, 200)
        self.assertEqual(
            sorted(i["run_id"] for i in body["data"]["items"]), sorted(expected_ids)
        )
        if other_day != day:
            status, body, _, _ = self.request(
                "GET", "/api/v1/run-logs?upload_date=" + other_day,
                headers=self.admin_headers(),
            )
            self.assertEqual(
                sorted(i["run_id"] for i in body["data"]["items"]),
                sorted(rid for ts, rid, *_ in seeds if time.strftime("%Y-%m-%d", time.localtime(ts)) == other_day),
            )

        # Invalid filters / pagination -> 400.
        for query in (
            "upload_date=2027-1-2",
            "page=0",
            "page=abc",
            "page_size=101",
            "result=unknown",
        ):
            status, body, _, _ = self.request(
                "GET", "/api/v1/run-logs?" + query, headers=self.admin_headers()
            )
            self.assertEqual(status, 400, query)
            self.assertNotEqual(body["code"], 0)

        # Detail + download.
        status, detail, _, _ = self.request(
            "GET", "/api/v1/run-logs/run-b0003", headers=self.admin_headers()
        )
        self.assertEqual(status, 200)
        self.assertEqual(detail["data"]["payload"]["run_id"], "run-b0003")
        self.assertEqual(detail["data"]["summary"]["success_count"], 1)

        status, parsed, raw, headers = self.request(
            "GET", "/api/v1/run-logs/run-b0003/download", headers=self.admin_headers()
        )
        self.assertEqual(status, 200)
        self.assertIn("attachment", headers.get("Content-Disposition", ""))
        self.assertIn("run-b0003.json", headers.get("Content-Disposition", ""))
        # Download body is the raw structured payload JSON (not an envelope).
        self.assertEqual(parsed["run_id"], "run-b0003")
        self.assertNotIn("data", parsed)
        self.assertEqual(parsed["shots"][0]["shot_index"], 0)

        status, _, _, _ = self.request(
            "GET", "/api/v1/run-logs/missing-run-01", headers=self.admin_headers()
        )
        self.assertEqual(status, 404)

    # ---- migration tests ----
    def test_migration_is_idempotent_and_preserves_existing_data(self):
        legacy_db = os.path.join(self.tempdir.name, "legacy.db")
        conn = sqlite3.connect(legacy_db)
        try:
            conn.executescript(
                """
                CREATE TABLE stats_online (
                  client_id TEXT PRIMARY KEY,
                  last_seen REAL NOT NULL
                );
                INSERT INTO stats_online (client_id, last_seen) VALUES ('client-x', 1767225600.0);
                CREATE TABLE run_logs (
                  run_id TEXT PRIMARY KEY,
                  app_version TEXT,
                  platform TEXT,
                  started_at TEXT,
                  finished_at TEXT,
                  exchange_id TEXT,
                  result TEXT,
                  payload TEXT,
                  created_at REAL
                );
                """
            )
            conn.execute(
                "INSERT INTO run_logs (run_id, app_version, platform, started_at, finished_at, "
                "exchange_id, result, payload, created_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                (
                    "legacy-run-0001",
                    "2.0.0",
                    "windows",
                    "2027-01-01T00:00:00.000Z",
                    "2027-01-01T00:00:10.000Z",
                    "10",
                    "success",
                    json.dumps({"run_id": "legacy-run-0001", "summary": {"success_count": 1}}),
                    1767225600.0,
                ),
            )
            conn.commit()
        finally:
            conn.close()

        # Migrate twice: must be idempotent and preserve existing stats tables/rows.
        conn = run_logs.connect_db(legacy_db)
        try:
            run_logs.migrate_run_logs_schema(conn)
            run_logs.migrate_run_logs_schema(conn)
            columns = {row["name"] for row in conn.execute("PRAGMA table_info(run_logs)")}
            for required in (
                "run_id", "upload_id", "schema_version", "app_version", "platform",
                "started_at", "finished_at", "exchange_id", "result", "payload", "created_at",
                "success_count", "shots_count", "breaker_reason", "cancelled_by_caller",
            ):
                self.assertIn(required, columns)
            legacy = conn.execute("SELECT * FROM run_logs WHERE run_id = 'legacy-run-0001'").fetchone()
            self.assertIsNotNone(legacy)
            self.assertTrue(legacy["upload_id"].startswith("ul-"))
            self.assertEqual(legacy["schema_version"], 1)
            self.assertEqual(legacy["app_version"], "2.0.0")
            online = conn.execute("SELECT COUNT(*) AS c FROM stats_online").fetchone()["c"]
            self.assertEqual(online, 1)
            # Indexes created.
            indexes = {row["name"] for row in conn.execute("PRAGMA index_list(run_logs)")}
            self.assertIn("idx_run_logs_run_id", indexes)
            self.assertIn("idx_run_logs_created_at", indexes)
            self.assertIn("idx_run_logs_app_version", indexes)
            self.assertIn("idx_run_logs_exchange_id", indexes)
            self.assertIn("idx_run_logs_result", indexes)
            # Duplicate upload of the legacy run_id returns the backfilled upload_id unchanged.
            before = legacy["upload_id"]
            response = run_logs.upload_run_log_payload(
                conn, sample_payload(run_id="legacy-run-0001"), now=1767312000.0
            )
            self.assertEqual(response["data"]["upload_id"], before)
            count = conn.execute("SELECT COUNT(*) AS c FROM run_logs").fetchone()["c"]
            self.assertEqual(count, 1)
        finally:
            conn.close()

    def test_init_db_on_fresh_path_creates_table_and_indexes(self):
        fresh = os.path.join(self.tempdir.name, "nested", "fresh.db")
        run_logs.init_db(fresh)
        conn = run_logs.connect_db(fresh)
        try:
            tables = {
                row["name"]
                for row in conn.execute("SELECT name FROM sqlite_master WHERE type='table'")
            }
            self.assertIn("run_logs", tables)
            indexes = {row["name"] for row in conn.execute("PRAGMA index_list(run_logs)")}
            self.assertIn("idx_run_logs_run_id", indexes)
            self.assertIn("idx_run_logs_created_at", indexes)
        finally:
            conn.close()


if __name__ == "__main__":
    unittest.main(verbosity=2)
