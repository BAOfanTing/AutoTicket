import ast
import json
import os
import sys
from pathlib import Path

import pytest

os.environ.setdefault("QT_QPA_PLATFORM", "offscreen")

from PyQt5.QtWidgets import QApplication

import constants
import gui


REPO_ROOT = Path(__file__).resolve().parent.parent
DESKTOP_DIR = REPO_ROOT / "desktop-py"


@pytest.fixture(scope="module")
def qapp():
    app = QApplication.instance() or QApplication([])
    yield app


def test_bundled_assets_and_requirements_present():
    assert Path(constants.get_resource_path("icon.ico")).is_file()
    assert Path(constants.get_resource_path("icons", "down-arrow.png")).is_file()

    req_text = (DESKTOP_DIR / "requirements.txt").read_text(encoding="utf-8")
    for pkg in ("requests", "pycryptodome", "PyQt5"):
        assert pkg in req_text

    spec_text = (DESKTOP_DIR / "AutoTicket.spec").read_text(encoding="utf-8")
    assert "icon.ico" in spec_text
    assert "down-arrow.png" in spec_text
    ast.parse(spec_text)


def test_frozen_config_path_uses_exe_dir_not_meipass(tmp_path, monkeypatch):
    exe_dir = tmp_path / "app"
    meipass_dir = tmp_path / "_MEI12345"
    exe_dir.mkdir()
    meipass_dir.mkdir()

    monkeypatch.setattr(sys, "frozen", True, raising=False)
    monkeypatch.setattr(sys, "executable", str(exe_dir / "AutoTicket.exe"))
    monkeypatch.setattr(sys, "_MEIPASS", str(meipass_dir), raising=False)

    cfg_path = constants.get_config_path()
    res_path = constants.get_resource_path("icon.ico")

    assert Path(cfg_path) == exe_dir / "config.json"
    assert str(meipass_dir) not in cfg_path
    assert Path(res_path) == meipass_dir / "icon.ico"


def test_safe_int():
    assert gui.safe_int(None) == 0
    assert gui.safe_int("") == 0
    assert gui.safe_int("120") == 120
    assert gui.safe_int("120.9") == 120
    assert gui.safe_int("bad", default=-1) == -1


def test_mainwindow_handles_corrupt_and_legacy_config(qapp, tmp_path, monkeypatch):
    cfg_file = tmp_path / "config.json"
    monkeypatch.setattr(gui, "get_config_path", lambda: str(cfg_file))
    monkeypatch.setattr(gui.stats_client, "CONFIG_FILE", str(cfg_file))
    monkeypatch.setattr(gui.stats_client, "_loaded", False)
    monkeypatch.setattr(gui.stats_client, "_client_id", "")
    monkeypatch.setattr(gui.stats_client, "_api_base", "")
    monkeypatch.setattr(gui.stats_client, "DEFAULT_API_BASE", "")
    monkeypatch.setattr(gui.stats_client, "is_enabled", lambda: False)
    monkeypatch.setattr(gui.MainWindow, "check_update", lambda self: None)
    monkeypatch.setattr(gui.MainWindow, "verify_session", lambda self: None)

    # 1. 损坏配置文件自动备份并降级启动
    cfg_file.write_text("{broken json", encoding="utf-8")
    win1 = gui.MainWindow()
    try:
        assert len(win1.profiles) == 1
        assert (tmp_path / "config.json.corrupt").exists()
    finally:
        win1.close()
        qapp.processEvents()

    # 2. 旧版单账号配置迁移为第一个 Profile
    legacy = {
        "login_name": "13800000000",
        "user_id": "u_legacy",
        "ses_id": "ses_legacy",
        "is_logged_in": False,
        "user_name": "测试用户",
        "remain_integral": "36",
        "exchange_id": "11",
    }
    cfg_file.write_text(json.dumps(legacy, ensure_ascii=False), encoding="utf-8")
    win2 = gui.MainWindow()
    try:
        assert len(win2.profiles) == 1
        assert win2.profiles[0]["auth"]["user_id"] == "u_legacy"
        assert win2.profiles[0]["config"]["exchange_id"] == "11"
    finally:
        win2.close()
        qapp.processEvents()
