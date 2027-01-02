#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
run_logs.py - AutoTicket 抢券运行日志服务端模块（纯标准库，零第三方依赖）

用途：作为 /opt/stats/stats_server.py 的同目录模块引入，提供：
  POST /api/v1/run-logs                 客户端上传运行日志（幂等，run_id 唯一）
  GET  /api/v1/run-logs                 管理员分页查询与筛选
  GET  /api/v1/run-logs/<run_id>        管理员查看单条完整 JSON
  GET  /api/v1/run-logs/<run_id>/download  管理员下载单条原始 payload JSON

部署方式见 docs/运行日志上传与分析文档.md 与 stats_server_run_logs.patch。

管理员鉴权说明：
  现有线上 stats_server.py 仅有统计上报/查询接口，没有后台管理鉴权体系可复用。
  本模块把鉴权封装在 admin_authorized(headers) 这一个函数中：
    - 默认校验 X-Admin-Token 或 Authorization: Bearer <token>
      与环境变量 RUN_LOGS_ADMIN_TOKEN（兼容 STATS_ADMIN_TOKEN）常量时间比较；
    - 未配置 token 时一律拒绝（401），绝不开放匿名查询。
  若后续接入现有后台鉴权，只需替换 admin_authorized(headers) 的实现，
  路由、分页筛选与响应结构均无需改动。
"""

import hmac
import json
import os
import re
import sqlite3
import sys
import time
import uuid
from urllib.parse import parse_qs, urlparse

MAX_RUN_LOG_BODY = 512 * 1024
DEFAULT_PAGE_SIZE = 20
MAX_PAGE_SIZE = 100
MAX_SCHEMA_VERSION = 100
ADMIN_TOKEN_ENV_NAMES = ("RUN_LOGS_ADMIN_TOKEN", "STATS_ADMIN_TOKEN")

RUN_ID_RE = re.compile(r"^[A-Za-z0-9_-]{8,64}$")
CLIENT_ID_RE = re.compile(r"^[A-Za-z0-9_-]{1,64}$")
DATE_RE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
VALID_RESULTS = ("success", "breaker", "cancelled", "failed")


class RunLogHttpError(Exception):
    def __init__(self, status, message):
        super().__init__(message)
        self.status = status
        self.message = message


def connect_db(db_path):
    conn = sqlite3.connect(db_path, timeout=10, isolation_level=None)
    conn.row_factory = sqlite3.Row
    conn.execute("PRAGMA journal_mode=WAL")
    conn.execute("PRAGMA synchronous=NORMAL")
    conn.execute("PRAGMA busy_timeout=5000")
    return conn


RUN_LOGS_DDL = """
CREATE TABLE IF NOT EXISTS run_logs (
  id                   INTEGER PRIMARY KEY AUTOINCREMENT,
  run_id               TEXT NOT NULL UNIQUE,
  upload_id            TEXT,
  schema_version       INTEGER NOT NULL DEFAULT 1,
  app_version          TEXT NOT NULL DEFAULT '',
  platform             TEXT NOT NULL DEFAULT 'unknown',
  started_at           TEXT,
  finished_at          TEXT,
  started_at_unix_ms   INTEGER,
  finished_at_unix_ms  INTEGER,
  exchange_id          TEXT NOT NULL DEFAULT '',
  result               TEXT NOT NULL DEFAULT 'failed',
  client_id            TEXT,
  planned_shots        INTEGER,
  sent_shots           INTEGER,
  cancelled_shots      INTEGER,
  success_count        INTEGER,
  shots_count          INTEGER,
  breaker_reason       TEXT,
  cancelled_by_caller  INTEGER,
  payload              TEXT NOT NULL,
  created_at           REAL NOT NULL
);
"""

RUN_LOG_COLUMNS = (
    ("upload_id", "TEXT"),
    ("schema_version", "INTEGER NOT NULL DEFAULT 1"),
    ("app_version", "TEXT NOT NULL DEFAULT ''"),
    ("platform", "TEXT NOT NULL DEFAULT 'unknown'"),
    ("started_at", "TEXT"),
    ("finished_at", "TEXT"),
    ("started_at_unix_ms", "INTEGER"),
    ("finished_at_unix_ms", "INTEGER"),
    ("exchange_id", "TEXT NOT NULL DEFAULT ''"),
    ("result", "TEXT NOT NULL DEFAULT 'failed'"),
    ("client_id", "TEXT"),
    ("planned_shots", "INTEGER"),
    ("sent_shots", "INTEGER"),
    ("cancelled_shots", "INTEGER"),
    ("success_count", "INTEGER"),
    ("shots_count", "INTEGER"),
    ("breaker_reason", "TEXT"),
    ("cancelled_by_caller", "INTEGER"),
    ("payload", "TEXT NOT NULL DEFAULT '{}'"),
    ("created_at", "REAL NOT NULL DEFAULT 0"),
)

RUN_LOG_INDEXES = (
    "CREATE UNIQUE INDEX IF NOT EXISTS idx_run_logs_run_id ON run_logs(run_id)",
    "CREATE INDEX IF NOT EXISTS idx_run_logs_created_at ON run_logs(created_at)",
    "CREATE INDEX IF NOT EXISTS idx_run_logs_app_version ON run_logs(app_version)",
    "CREATE INDEX IF NOT EXISTS idx_run_logs_exchange_id ON run_logs(exchange_id)",
    "CREATE INDEX IF NOT EXISTS idx_run_logs_result ON run_logs(result)",
    "CREATE INDEX IF NOT EXISTS idx_run_logs_platform ON run_logs(platform)",
)


def migrate_run_logs_schema(conn):
    """Creates/migrates the run_logs table idempotently.

    Safe on a fresh DB and on an existing stats DB. Older run_logs tables
    missing columns are upgraded with ALTER TABLE; legacy rows get an
    upload_id backfilled so duplicate uploads stay idempotent.
    """
    conn.executescript(RUN_LOGS_DDL)
    existing = {row["name"] for row in conn.execute("PRAGMA table_info(run_logs)")}
    for name, decl in RUN_LOG_COLUMNS:
        if name not in existing:
            conn.execute("ALTER TABLE run_logs ADD COLUMN %s %s" % (name, decl))
    legacy_rows = conn.execute(
        "SELECT rowid AS rid FROM run_logs WHERE upload_id IS NULL OR upload_id = ''"
    ).fetchall()
    for row in legacy_rows:
        conn.execute(
            "UPDATE run_logs SET upload_id = ? WHERE rowid = ?",
            ("ul-" + uuid.uuid4().hex, row["rid"]),
        )
    for statement in RUN_LOG_INDEXES:
        conn.execute(statement)


def init_db(db_path):
    """Initializes the run_logs schema in the given SQLite DB path."""
    parent = os.path.dirname(os.path.abspath(db_path))
    if parent:
        os.makedirs(parent, exist_ok=True)
    conn = connect_db(db_path)
    try:
        migrate_run_logs_schema(conn)
    finally:
        conn.close()


def iso_from_ts(ts):
    """Formats a Unix timestamp (seconds, float) as ISO8601 UTC with ms."""
    try:
        value = float(ts)
    except (TypeError, ValueError):
        value = 0.0
    millis = int(round((value % 1) * 1000))
    if millis >= 1000:
        millis = 999
    return time.strftime("%Y-%m-%dT%H:%M:%S", time.gmtime(value)) + ".%03dZ" % millis


def _as_int(value):
    if isinstance(value, bool):
        return None
    if isinstance(value, int):
        return value
    if isinstance(value, float) and value.is_integer():
        return int(value)
    return None


def _optional_text(value, max_len=256):
    if value is None:
        return None
    if not isinstance(value, str):
        return None
    return value[:max_len]


def classify_result(payload):
    """Classifies the run result: success / breaker / cancelled / failed."""
    summary = payload.get("summary") if isinstance(payload.get("summary"), dict) else {}
    success_count = _as_int(summary.get("success_count"))
    breaker = summary.get("breaker_reason")
    cancelled = summary.get("cancelled_by_caller") is True
    if success_count is not None and success_count > 0:
        return "success"
    if isinstance(breaker, str) and breaker.strip():
        return "breaker"
    if cancelled:
        return "cancelled"
    return "failed"


def upload_run_log_payload(conn, payload, now=None):
    """Validates, classifies and persists one run-log payload idempotently.

    Returns the success response dict:
      {"code": 0, "message": "success",
       "data": {"upload_id", "run_id", "uploaded_at"}}
    Re-uploading an existing run_id returns the original upload_id and
    uploaded_at without modifying the stored payload.
    """
    if not isinstance(payload, dict):
        raise RunLogHttpError(400, "request body must be a json object")
    try:
        serialized = json.dumps(payload, ensure_ascii=False, separators=(",", ":"))
    except (TypeError, ValueError):
        raise RunLogHttpError(400, "invalid json payload")
    if len(serialized.encode("utf-8")) > MAX_RUN_LOG_BODY:
        raise RunLogHttpError(413, "request body too large (max 512KB)")

    run_id = payload.get("run_id")
    if not isinstance(run_id, str) or not RUN_ID_RE.fullmatch(run_id):
        raise RunLogHttpError(400, "invalid run_id")

    schema_version = payload.get("schema_version", 1)
    if (
        isinstance(schema_version, bool)
        or not isinstance(schema_version, int)
        or not (1 <= schema_version <= MAX_SCHEMA_VERSION)
    ):
        raise RunLogHttpError(400, "invalid schema_version")

    app_version = payload.get("app_version", "")
    if app_version is None:
        app_version = ""
    if not isinstance(app_version, str) or len(app_version) > 64:
        raise RunLogHttpError(400, "invalid app_version")

    platform = payload.get("platform", "unknown")
    if platform is None:
        platform = "unknown"
    if not isinstance(platform, str) or len(platform) > 32:
        raise RunLogHttpError(400, "invalid platform")
    platform = platform.strip() or "unknown"

    started_at = payload.get("started_at")
    finished_at = payload.get("finished_at")
    if started_at is not None and not isinstance(started_at, str):
        raise RunLogHttpError(400, "invalid started_at")
    if finished_at is not None and not isinstance(finished_at, str):
        raise RunLogHttpError(400, "invalid finished_at")

    config = payload.get("config") if isinstance(payload.get("config"), dict) else {}
    exchange_id_raw = config.get("exchange_id")
    exchange_id = exchange_id_raw.strip() if isinstance(exchange_id_raw, str) else ""
    if len(exchange_id) > 64:
        raise RunLogHttpError(400, "invalid exchange_id")

    summary = payload.get("summary") if isinstance(payload.get("summary"), dict) else {}
    planned_shots = _as_int(summary.get("planned_shots"))
    sent_shots = _as_int(summary.get("sent_shots"))
    cancelled_shots = _as_int(summary.get("cancelled_shots"))
    success_count = _as_int(summary.get("success_count"))
    breaker_reason = _optional_text(summary.get("breaker_reason"), 64)
    cancelled_raw = summary.get("cancelled_by_caller")
    cancelled_by_caller = 1 if cancelled_raw is True else (0 if cancelled_raw is False else None)
    shots = payload.get("shots") if isinstance(payload.get("shots"), list) else []
    shots_count = len(shots)
    result = classify_result(payload)

    client_id = payload.get("client_id")
    if not isinstance(client_id, str) or not CLIENT_ID_RE.fullmatch(client_id):
        client_id = None

    created_at = time.time() if now is None else float(now)
    upload_id = "ul-" + uuid.uuid4().hex
    conn.execute(
        "INSERT OR IGNORE INTO run_logs ("
        "run_id, upload_id, schema_version, app_version, platform, "
        "started_at, finished_at, started_at_unix_ms, finished_at_unix_ms, "
        "exchange_id, result, client_id, planned_shots, sent_shots, "
        "cancelled_shots, success_count, shots_count, breaker_reason, "
        "cancelled_by_caller, payload, created_at"
        ") VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        (
            run_id,
            upload_id,
            schema_version,
            app_version[:64],
            platform,
            started_at,
            finished_at,
            _as_int(payload.get("started_at_unix_ms")),
            _as_int(payload.get("finished_at_unix_ms")),
            exchange_id,
            result,
            client_id,
            planned_shots,
            sent_shots,
            cancelled_shots,
            success_count,
            shots_count,
            breaker_reason,
            cancelled_by_caller,
            serialized,
            created_at,
        ),
    )
    row = conn.execute("SELECT * FROM run_logs WHERE run_id = ?", (run_id,)).fetchone()
    if row is None:
        raise RunLogHttpError(500, "failed to persist run log")
    return {
        "code": 0,
        "message": "success",
        "data": {
            "upload_id": row["upload_id"],
            "run_id": row["run_id"],
            "uploaded_at": iso_from_ts(row["created_at"]),
        },
    }


def expected_admin_token():
    for name in ADMIN_TOKEN_ENV_NAMES:
        value = os.environ.get(name, "").strip()
        if value:
            return value
    return ""


def extract_admin_token(headers):
    token = (headers.get("X-Admin-Token") or "").strip()
    if token:
        return token
    auth = (headers.get("Authorization") or "").strip()
    if auth.lower().startswith("bearer "):
        return auth[7:].strip()
    return ""


def admin_authorized(headers):
    """Admin auth hook. Replace this function to plug in an existing admin auth.

    Existing stats_server.py has no admin backend auth, so this default checks
    a shared admin token from the environment. Unconfigured => always deny.
    """
    expected = expected_admin_token()
    if not expected:
        return False, "admin query disabled: RUN_LOGS_ADMIN_TOKEN is not configured"
    provided = extract_admin_token(headers)
    if not provided or not hmac.compare_digest(provided, expected):
        return False, "unauthorized"
    return True, ""


def _parse_positive_int(qs, name, default, minimum, maximum):
    values = qs.get(name)
    if not values:
        return default
    try:
        value = int(values[0])
    except (TypeError, ValueError):
        raise RunLogHttpError(400, "invalid %s" % name)
    if value < minimum or value > maximum:
        raise RunLogHttpError(400, "invalid %s" % name)
    return value


def parse_admin_query(query_string):
    qs = parse_qs(query_string or "", keep_blank_values=False)

    def one(name):
        values = qs.get(name)
        if not values:
            return None
        value = values[0].strip()
        return value or None

    upload_date = one("upload_date")
    if upload_date is not None and not DATE_RE.fullmatch(upload_date):
        raise RunLogHttpError(400, "invalid upload_date (expected YYYY-MM-DD)")
    app_version = one("app_version")
    exchange_id = one("exchange_id")
    result = one("result")
    if result is not None and result not in VALID_RESULTS:
        raise RunLogHttpError(400, "invalid result")
    platform = one("platform")
    page = _parse_positive_int(qs, "page", 1, 1, 10 ** 9)
    page_size = _parse_positive_int(qs, "page_size", DEFAULT_PAGE_SIZE, 1, MAX_PAGE_SIZE)
    return {
        "upload_date": upload_date,
        "app_version": app_version,
        "exchange_id": exchange_id,
        "result": result,
        "platform": platform,
        "page": page,
        "page_size": page_size,
    }


def query_run_logs(
    conn,
    upload_date=None,
    app_version=None,
    exchange_id=None,
    result=None,
    platform=None,
    page=1,
    page_size=DEFAULT_PAGE_SIZE,
):
    if page < 1:
        raise RunLogHttpError(400, "invalid page")
    if page_size < 1 or page_size > MAX_PAGE_SIZE:
        raise RunLogHttpError(400, "invalid page_size")

    where = []
    args = []
    if upload_date:
        where.append("date(created_at, 'unixepoch', 'localtime') = ?")
        args.append(upload_date)
    if app_version:
        where.append("app_version = ?")
        args.append(app_version)
    if exchange_id:
        where.append("exchange_id = ?")
        args.append(exchange_id)
    if result:
        where.append("result = ?")
        args.append(result)
    if platform:
        where.append("platform = ?")
        args.append(platform)
    where_sql = (" WHERE " + " AND ".join(where)) if where else ""

    total = conn.execute(
        "SELECT COUNT(*) AS c FROM run_logs" + where_sql, args
    ).fetchone()["c"]
    offset = (page - 1) * page_size
    rows = conn.execute(
        "SELECT run_id, upload_id, schema_version, app_version, platform, "
        "started_at, finished_at, started_at_unix_ms, finished_at_unix_ms, "
        "exchange_id, result, client_id, planned_shots, sent_shots, "
        "cancelled_shots, success_count, shots_count, breaker_reason, "
        "cancelled_by_caller, created_at "
        "FROM run_logs" + where_sql + " ORDER BY created_at DESC, rowid DESC "
        "LIMIT ? OFFSET ?",
        args + [page_size, offset],
    ).fetchall()
    items = []
    for row in rows:
        items.append(
            {
                "run_id": row["run_id"],
                "upload_id": row["upload_id"],
                "schema_version": row["schema_version"],
                "app_version": row["app_version"],
                "platform": row["platform"],
                "started_at": row["started_at"],
                "finished_at": row["finished_at"],
                "started_at_unix_ms": row["started_at_unix_ms"],
                "finished_at_unix_ms": row["finished_at_unix_ms"],
                "exchange_id": row["exchange_id"],
                "result": row["result"],
                "client_id": row["client_id"],
                "planned_shots": row["planned_shots"],
                "sent_shots": row["sent_shots"],
                "cancelled_shots": row["cancelled_shots"],
                "success_count": row["success_count"],
                "shots_count": row["shots_count"],
                "breaker_reason": row["breaker_reason"],
                "cancelled_by_caller": (
                    bool(row["cancelled_by_caller"])
                    if row["cancelled_by_caller"] is not None
                    else None
                ),
                "created_at": row["created_at"],
                "uploaded_at": iso_from_ts(row["created_at"]),
            }
        )
    total_pages = (total + page_size - 1) // page_size if total > 0 else 0
    return {
        "items": items,
        "page": page,
        "page_size": page_size,
        "total": total,
        "total_pages": total_pages,
    }


def get_run_log_detail(conn, run_id):
    if not isinstance(run_id, str) or not RUN_ID_RE.fullmatch(run_id):
        raise RunLogHttpError(400, "invalid run_id")
    row = conn.execute("SELECT * FROM run_logs WHERE run_id = ?", (run_id,)).fetchone()
    if row is None:
        raise RunLogHttpError(404, "run log not found")
    payload = None
    try:
        payload = json.loads(row["payload"])
    except (TypeError, ValueError):
        payload = None
    return {
        "run_id": row["run_id"],
        "upload_id": row["upload_id"],
        "schema_version": row["schema_version"],
        "app_version": row["app_version"],
        "platform": row["platform"],
        "started_at": row["started_at"],
        "finished_at": row["finished_at"],
        "started_at_unix_ms": row["started_at_unix_ms"],
        "finished_at_unix_ms": row["finished_at_unix_ms"],
        "exchange_id": row["exchange_id"],
        "result": row["result"],
        "client_id": row["client_id"],
        "planned_shots": row["planned_shots"],
        "sent_shots": row["sent_shots"],
        "cancelled_shots": row["cancelled_shots"],
        "success_count": row["success_count"],
        "shots_count": row["shots_count"],
        "breaker_reason": row["breaker_reason"],
        "cancelled_by_caller": (
            bool(row["cancelled_by_caller"])
            if row["cancelled_by_caller"] is not None
            else None
        ),
        "created_at": row["created_at"],
        "uploaded_at": iso_from_ts(row["created_at"]),
        "summary": (
            payload.get("summary")
            if isinstance(payload, dict) and isinstance(payload.get("summary"), dict)
            else None
        ),
        "payload": payload,
    }


# ==================== HTTP glue ====================

def read_json_body(handler, limit=MAX_RUN_LOG_BODY):
    raw_length = handler.headers.get("Content-Length")
    if raw_length is None:
        raise RunLogHttpError(411, "Content-Length required")
    try:
        length = int(raw_length)
    except (TypeError, ValueError):
        raise RunLogHttpError(400, "invalid Content-Length")
    if length < 0:
        raise RunLogHttpError(400, "invalid Content-Length")
    if length > limit:
        raise RunLogHttpError(413, "request body too large (max 512KB)")
    raw = handler.rfile.read(length) if length > 0 else b""
    if len(raw) > limit:
        raise RunLogHttpError(413, "request body too large (max 512KB)")
    if not raw:
        raise RunLogHttpError(400, "empty request body")
    try:
        parsed = json.loads(raw.decode("utf-8"))
    except Exception as exc:
        raise RunLogHttpError(400, "invalid json: %s" % exc)
    if not isinstance(parsed, dict):
        raise RunLogHttpError(400, "request body must be a json object")
    return parsed


def _error_body(status, message):
    return {"code": status, "message": message, "data": None}


def handle_http_post(handler, path, conn):
    """Handles POST /api/v1/run-logs. Returns True when the path matched."""
    if path != "/api/v1/run-logs":
        return False
    try:
        payload = read_json_body(handler)
        body = upload_run_log_payload(conn, payload)
        status = 200
    except RunLogHttpError as exc:
        status, body = exc.status, _error_body(exc.status, exc.message)
    except Exception as exc:
        sys.stderr.write("[run-logs] upload error: %s\n" % exc)
        sys.stderr.flush()
        status, body = 500, _error_body(500, "server error")
    handler._json(status, body)
    return True


def _send_download(handler, run_id, payload):
    body = json.dumps(payload, ensure_ascii=False, indent=2).encode("utf-8")
    handler.send_response(200)
    handler.send_header("Content-Type", "application/json; charset=utf-8")
    handler.send_header(
        "Content-Disposition", 'attachment; filename="%s.json"' % run_id
    )
    handler.send_header("Content-Length", str(len(body)))
    handler.send_header("Cache-Control", "no-store")
    handler.send_header("Access-Control-Allow-Origin", "*")
    handler.end_headers()
    handler.wfile.write(body)


def handle_http_get(handler, path, conn):
    """Handles admin run-log GET endpoints. Returns True when matched."""
    if path == "/api/v1/run-logs":
        authorized, reason = admin_authorized(handler.headers)
        if not authorized:
            handler._json(401, _error_body(401, reason))
            return True
        try:
            filters = parse_admin_query(urlparse(handler.path).query)
            data = query_run_logs(conn, **filters)
            handler._json(200, {"code": 0, "message": "success", "data": data})
        except RunLogHttpError as exc:
            handler._json(exc.status, _error_body(exc.status, exc.message))
        except Exception as exc:
            sys.stderr.write("[run-logs] query error: %s\n" % exc)
            sys.stderr.flush()
            handler._json(500, _error_body(500, "server error"))
        return True

    prefix = "/api/v1/run-logs/"
    if not path.startswith(prefix):
        return False
    authorized, reason = admin_authorized(handler.headers)
    if not authorized:
        handler._json(401, _error_body(401, reason))
        return True
    rest = path[len(prefix):]
    download = rest.endswith("/download")
    run_id = rest[: -len("/download")] if download else rest
    try:
        detail = get_run_log_detail(conn, run_id)
    except RunLogHttpError as exc:
        handler._json(exc.status, _error_body(exc.status, exc.message))
        return True
    except Exception as exc:
        sys.stderr.write("[run-logs] detail error: %s\n" % exc)
        sys.stderr.flush()
        handler._json(500, _error_body(500, "server error"))
        return True
    if download:
        _send_download(handler, run_id, detail.get("payload"))
        return True
    handler._json(200, {"code": 0, "message": "success", "data": detail})
    return True
