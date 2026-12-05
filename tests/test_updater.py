import hashlib
import json
import os
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

import pytest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PyQt5.QtCore import QEventLoop, QTimer
from PyQt5.QtWidgets import QApplication

import gui
import updater


@pytest.fixture(scope="module")
def qapp():
    app = QApplication.instance() or QApplication([])
    yield app


def _run_thread_and_collect(thread, signal, timeout_ms=5000):
    results = []
    loop = QEventLoop()

    def _on_signal(*args):
        results.append(args)
        loop.quit()

    signal.connect(_on_signal)
    timer = QTimer()
    timer.setSingleShot(True)
    timer.timeout.connect(loop.quit)
    timer.start(timeout_ms)
    thread.start()
    loop.exec_()
    thread.wait(timeout_ms)
    return results


@pytest.fixture
def local_update_server():
    pe_payload = b"MZ" + (b"ATKT" * 32768)
    pe_sha256 = hashlib.sha256(pe_payload).hexdigest()
    html_payload = b"<html><body>error</body></html>"
    html_sha256 = hashlib.sha256(html_payload).hexdigest()
    port_holder = [0]

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, fmt, *args):
            pass

        def do_GET(self):
            path = self.path.split("?", 1)[0]
            base = f"http://127.0.0.1:{port_holder[0]}"
            if path == "/updates/latest.json":
                payload = {
                    "version": "v2.1.0",
                    "download_url": "/updates/AutoTicket.exe",
                    "sha256_url": "/updates/SHA256SUMS.txt",
                    "size": len(pe_payload),
                    "notes": "支持应用内自动更新与校验",
                    "force": False,
                }
                body = json.dumps(payload).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            elif path == "/github/api/releases/latest":
                payload = {
                    "tag_name": "v2.2.0",
                    "body": "GitHub Release 更新说明",
                    "published_at": "2026-12-05T10:00:00Z",
                    "assets": [
                        {
                            "name": "AutoTicket.exe",
                            "size": len(pe_payload),
                            "browser_download_url": f"{base}/updates/AutoTicket.exe",
                        },
                        {
                            "name": "SHA256SUMS.txt",
                            "browser_download_url": f"{base}/updates/SHA256SUMS.txt",
                        },
                    ],
                }
                body = json.dumps(payload).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            elif path == "/updates/SHA256SUMS.txt":
                body = f"{'0' * 64}  Other.zip\n{pe_sha256}  AutoTicket.exe\n".encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "text/plain; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            elif path == "/updates/up_to_date.json":
                payload = {
                    "code": 0,
                    "msg": "ok",
                    "data": {
                        "version": updater.CURRENT_VERSION,
                        "download_url": "/updates/AutoTicket.exe",
                        "sha256": pe_sha256,
                    },
                }
                body = json.dumps(payload).encode("utf-8")
                self.send_response(200)
                self.send_header("Content-Type", "application/json; charset=utf-8")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
            elif path == "/updates/bad.json":
                self.send_response(500)
                self.end_headers()
            elif path == "/updates/AutoTicket.exe":
                self.send_response(200)
                self.send_header("Content-Type", "application/octet-stream")
                self.send_header("Content-Length", str(len(pe_payload)))
                self.end_headers()
                self.wfile.write(pe_payload)
            elif path == "/updates/not_exe.exe":
                self.send_response(200)
                self.send_header("Content-Type", "text/html")
                self.send_header("Content-Length", str(len(html_payload)))
                self.end_headers()
                self.wfile.write(html_payload)
            else:
                self.send_response(404)
                self.end_headers()

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    port = server.server_address[1]
    port_holder[0] = port
    t = threading.Thread(target=server.serve_forever, daemon=True)
    t.start()
    try:
        yield {
            "base": f"http://127.0.0.1:{port}",
            "pe_payload": pe_payload,
            "pe_sha256": pe_sha256,
            "html_sha256": html_sha256,
        }
    finally:
        server.shutdown()
        server.server_close()


def test_version_parsing_and_semver_comparison():
    assert updater.DEFAULT_UPDATE_URL == "https://github.com/BAOfanTing/AutoTicket/releases/latest/download/latest.json"
    assert updater.GITHUB_RELEASE_API_URL == "https://api.github.com/repos/BAOfanTing/AutoTicket/releases/latest"
    assert updater.normalize_version(" v2.0.1 ") == "2.0.1"
    assert updater.compare_versions("v2.0.1", "2.0.0") == 1
    assert updater.compare_versions("2.0.1", "2.0.1-beta.2") == 1
    assert updater.compare_versions("2.0.1-beta.2", "2.0.1-beta.1") == 1
    assert updater.compare_versions("2.0.1-alpha", "2.0.1-1") == 1

    checker = updater.UpdateChecker(updater.DEFAULT_UPDATE_URL)
    assert checker.is_newer_version("v2.0.1", "2.0.0") is True
    assert checker.is_newer_version("2.0.1-rc.1", "2.0.1") is False
    assert checker.is_newer_version("", "2.0.0") is False


def test_manifest_and_sha256_parsing():
    digest = "a" * 64
    sums_text = f"{'b' * 64}  other.zip\n{digest} *AutoTicket.exe\n"
    assert updater.parse_sha256_text(sums_text) == digest
    assert updater.parse_sha256_text(digest.upper()) == digest

    parsed = updater.parse_update_manifest(
        {
            "code": 0,
            "msg": "ok",
            "data": {
                "version": "v2.0.5",
                "download_url": "AutoTicket.exe",
                "sha256": digest.upper(),
                "size": "12345",
                "changelog": "修复若干问题",
            },
        },
        base_url="https://github.com/BAOfanTing/AutoTicket/releases/latest/download/latest.json",
    )
    assert parsed["latest_version"] == "2.0.5"
    assert parsed["download_url"] == "https://github.com/BAOfanTing/AutoTicket/releases/latest/download/AutoTicket.exe"
    assert parsed["sha256"] == digest
    assert parsed["size"] == 12345
    assert parsed["notes"] == "修复若干问题"

    gh_parsed = updater.parse_update_manifest(
        {
            "tag_name": "v2.0.6",
            "body": "Release notes body",
            "published_at": "2026-12-05T00:00:00Z",
            "assets": [
                {
                    "name": "AutoTicket.exe",
                    "size": 654321,
                    "digest": f"sha256:{digest.upper()}",
                    "browser_download_url": "https://github.com/BAOfanTing/AutoTicket/releases/download/v2.0.6/AutoTicket.exe",
                }
            ],
        }
    )
    assert gh_parsed["latest_version"] == "2.0.6"
    assert gh_parsed["sha256"] == digest
    assert gh_parsed["size"] == 654321
    assert gh_parsed["notes"] == "Release notes body"

    bad_scheme = updater.parse_update_manifest({"version": "2.0.5", "download_url": "javascript:alert(1)"})
    assert bad_scheme["download_url"] == ""

    with pytest.raises(ValueError):
        updater.parse_update_manifest({"code": 500, "msg": "server error", "data": None})


def test_update_checker_http_flows(qapp, local_update_server, monkeypatch):
    base = local_update_server["base"]

    checker_new = updater.UpdateChecker(f"{base}/updates/latest.json", current_version="2.0.0", manual=True)
    res_new = _run_thread_and_collect(checker_new, checker_new.sig_result)
    assert len(res_new) == 1
    info = res_new[0][0]
    assert info["ok"] is True
    assert info["has_update"] is True
    assert info["latest_version"] == "2.1.0"
    assert info["download_url"] == f"{base}/updates/AutoTicket.exe"
    assert info["sha256"] == local_update_server["pe_sha256"]
    assert info["manual"] is True

    checker_same = updater.UpdateChecker(f"{base}/updates/up_to_date.json", current_version=updater.CURRENT_VERSION)
    res_same = _run_thread_and_collect(checker_same, checker_same.sig_result)
    assert res_same[0][0]["ok"] is True
    assert res_same[0][0]["has_update"] is False

    checker_err = updater.UpdateChecker(f"{base}/updates/bad.json", current_version="2.0.0")
    res_err = _run_thread_and_collect(checker_err, checker_err.sig_result)
    assert res_err[0][0]["ok"] is False
    assert res_err[0][0]["has_update"] is False
    assert res_err[0][0]["message"]

    # 默认地址返回 404 时自动回退到 GitHub Releases API 并解析 SHA256SUMS.txt
    with monkeypatch.context() as mp:
        mp.setattr(updater, "DEFAULT_UPDATE_URL", f"{base}/missing/latest.json")
        mp.setattr(updater, "GITHUB_RELEASE_API_URL", f"{base}/github/api/releases/latest")
        checker_fb = updater.UpdateChecker(current_version="2.0.0")
        res_fb = _run_thread_and_collect(checker_fb, checker_fb.sig_result)
        fb_info = res_fb[0][0]
        assert fb_info["ok"] is True
        assert fb_info["has_update"] is True
        assert fb_info["latest_version"] == "2.2.0"
        assert fb_info["sha256"] == local_update_server["pe_sha256"]
        assert fb_info["notes"] == "GitHub Release 更新说明"

        mp.setattr(updater, "GITHUB_RELEASE_API_URL", f"{base}/missing/api")
        checker_404 = updater.UpdateChecker(current_version="2.0.0")
        res_404 = _run_thread_and_collect(checker_404, checker_404.sig_result)
        assert res_404[0][0]["ok"] is False
        assert "Release" in res_404[0][0]["message"]


def test_update_downloader_verify_and_errors(qapp, tmp_path, local_update_server):
    base = local_update_server["base"]
    target_exe = tmp_path / "AutoTicket.exe"

    progress_events = []
    dl_ok = updater.UpdateDownloader(
        f"{base}/updates/AutoTicket.exe",
        local_update_server["pe_sha256"],
        target_exe=str(target_exe),
    )
    dl_ok.sig_progress.connect(lambda d, t: progress_events.append((d, t)))
    res_ok = _run_thread_and_collect(dl_ok, dl_ok.sig_finished)
    ok, staged_path, msg = res_ok[0]
    assert ok is True, msg
    assert Path(staged_path) == tmp_path / "AutoTicket.exe.new"
    assert Path(staged_path).read_bytes() == local_update_server["pe_payload"]
    assert not (tmp_path / "AutoTicket.exe.downloading").exists()
    assert progress_events[-1][0] == len(local_update_server["pe_payload"])
    Path(staged_path).unlink()

    dl_bad_sha = updater.UpdateDownloader(
        f"{base}/updates/AutoTicket.exe",
        "f" * 64,
        target_exe=str(target_exe),
    )
    res_bad = _run_thread_and_collect(dl_bad_sha, dl_bad_sha.sig_finished)
    assert res_bad[0][0] is False
    assert "SHA256" in res_bad[0][2]
    assert not (tmp_path / "AutoTicket.exe.downloading").exists()
    assert not (tmp_path / "AutoTicket.exe.new").exists()

    dl_no_sha = updater.UpdateDownloader(
        f"{base}/updates/AutoTicket.exe",
        "",
        target_exe=str(target_exe),
    )
    res_no_sha = _run_thread_and_collect(dl_no_sha, dl_no_sha.sig_finished)
    assert res_no_sha[0][0] is False
    assert "SHA256" in res_no_sha[0][2]

    dl_not_exe = updater.UpdateDownloader(
        f"{base}/updates/not_exe.exe",
        local_update_server["html_sha256"],
        target_exe=str(target_exe),
    )
    res_not_exe = _run_thread_and_collect(dl_not_exe, dl_not_exe.sig_finished)
    assert res_not_exe[0][0] is False
    assert "可执行文件" in res_not_exe[0][2]


@pytest.mark.skipif(os.name != "nt", reason="Windows PowerShell self-replacement test")
def test_windows_self_update_replacement_with_unicode_path(tmp_path):
    app_dir = tmp_path / "中文 目录 (AutoTicket)"
    app_dir.mkdir()
    target_exe = app_dir / "AutoTicket.exe"
    staged_exe = app_dir / "AutoTicket.exe.new"
    backup_exe = app_dir / "AutoTicket.exe.bak"

    target_exe.write_bytes(b"OLD_BINARY")
    staged_exe.write_bytes(b"NEW_BINARY")

    ok, proc = updater.launch_windows_self_update(
        str(staged_exe),
        target_exe=str(target_exe),
        pid=0,
        launch_target=False,
    )
    assert ok is True, proc
    rc = proc.wait(timeout=20)
    assert rc == 0
    assert target_exe.read_bytes() == b"NEW_BINARY"
    assert not staged_exe.exists()
    assert not backup_exe.exists()

    ok_missing, err_missing = updater.launch_windows_self_update(str(staged_exe), target_exe=str(target_exe))
    assert ok_missing is False
    assert "不存在" in err_missing
    assert target_exe.read_bytes() == b"NEW_BINARY"


def test_mainwindow_update_config_skip_and_dialog(qapp, tmp_path, monkeypatch, local_update_server):
    cfg_file = tmp_path / "config.json"
    cfg_file.write_text(
        json.dumps(
            {
                "profiles": [],
                "skipped_version": "v2.0.5",
                "update_url": "https://github.com/BAOfanTing/AutoTicket/releases/latest/download/custom.json",
            },
            ensure_ascii=False,
        ),
        encoding="utf-8",
    )
    monkeypatch.setattr(gui, "get_config_path", lambda: str(cfg_file))
    monkeypatch.setattr(gui.stats_client, "CONFIG_FILE", str(cfg_file))
    monkeypatch.setattr(gui.stats_client, "_loaded", False)
    monkeypatch.setattr(gui.stats_client, "_client_id", "")
    monkeypatch.setattr(gui.stats_client, "_api_base", "")
    monkeypatch.setattr(gui.stats_client, "DEFAULT_API_BASE", "")
    monkeypatch.setattr(gui.stats_client, "is_enabled", lambda: False)
    monkeypatch.setattr(gui.MainWindow, "check_update", lambda self, manual=False: None)
    monkeypatch.setattr(gui.MainWindow, "verify_session", lambda self: None)

    win = gui.MainWindow()
    try:
        assert win.skipped_version == "2.0.5"
        assert win.update_url == "https://github.com/BAOfanTing/AutoTicket/releases/latest/download/custom.json"
        win.save_config()
        saved = json.loads(cfg_file.read_text(encoding="utf-8"))
        assert saved["skipped_version"] == "2.0.5"
        assert saved["update_url"] == "https://github.com/BAOfanTing/AutoTicket/releases/latest/download/custom.json"

        win._on_update_checked({"ok": False, "has_update": False, "manual": False, "message": "连接超时"})
        log_text = win.log_display.toPlainText()
        assert "连接超时" in log_text
        assert "当前已是最新版本" not in log_text

        with monkeypatch.context() as mp:
            opened = []
            class FakeDialog:
                def __init__(self, info, **kw):
                    opened.append(info["latest_version"])
                    self.action = "later"
                    self.staged_path = ""
                def exec_(self):
                    return 0
            mp.setattr(gui, "UpdateDialog", FakeDialog)
            win._on_update_checked(
                {
                    "ok": True,
                    "has_update": True,
                    "latest_version": "2.0.5",
                    "manual": False,
                    "force": False,
                }
            )
            assert opened == []

            # force=True 时即使曾跳过该版本也应弹窗提醒
            win._on_update_checked(
                {
                    "ok": True,
                    "has_update": True,
                    "latest_version": "2.0.5",
                    "manual": False,
                    "force": True,
                }
            )
            assert opened == ["2.0.5"]
    finally:
        win.close()
        qapp.processEvents()

    sample_info = {
        "latest_version": "2.1.0",
        "current_version": "2.0.0",
        "download_url": f"{local_update_server['base']}/updates/AutoTicket.exe",
        "sha256": local_update_server["pe_sha256"],
        "size": len(local_update_server["pe_payload"]),
        "notes": "更新日志测试",
    }
    dlg_src = gui.UpdateDialog(sample_info, is_frozen=False)
    assert dlg_src.can_auto_update is False
    assert dlg_src.action_btn.text() == "前往下载"
    dlg_src.close()

    target_exe = tmp_path / "dialog_test" / "AutoTicket.exe"
    dlg_frozen = gui.UpdateDialog(sample_info, is_frozen=True, target_exe=str(target_exe))
    assert dlg_frozen.can_auto_update is True
    assert dlg_frozen.action_btn.text() == "立即更新"
    loop = QEventLoop()
    dlg_frozen.accepted.connect(loop.quit)
    timer = QTimer()
    timer.setSingleShot(True)
    timer.timeout.connect(loop.quit)
    timer.start(5000)
    dlg_frozen._start_download()
    loop.exec_()
    if dlg_frozen.downloader:
        dlg_frozen.downloader.wait(5000)
    assert dlg_frozen.action == "restart"
    assert Path(dlg_frozen.staged_path) == target_exe.parent / "AutoTicket.exe.new"
    assert Path(dlg_frozen.staged_path).read_bytes() == local_update_server["pe_payload"]
    dlg_frozen.close()

    no_sha_info = dict(sample_info, sha256="")
    dlg_no_sha = gui.UpdateDialog(no_sha_info, is_frozen=True)
    assert dlg_no_sha.can_auto_update is False
    assert dlg_no_sha.action_btn.text() == "前往下载"
    dlg_no_sha.close()
