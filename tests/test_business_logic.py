import json
from types import SimpleNamespace

import AutoTicket
import stats_client
import updater
from tests.test_crypto_and_payload import _encrypt_like_server


def test_already_done_and_step_ok():
    assert AutoTicket.is_already_done_msg("该积分规则当日已到积分上限次数") is True
    assert AutoTicket.is_already_done_msg("余额不足") is False
    assert AutoTicket.is_already_done_msg("") is False

    assert AutoTicket.is_step_ok({"result": "0", "msg": "ok"}) is True
    assert AutoTicket.is_step_ok({"result": "1", "msg": "今日已完成"}) is True
    assert AutoTicket.is_step_ok({"result": "1", "msg": "系统错误"}) is False
    assert AutoTicket.is_step_ok(None) is False


def test_format_result_text_variants():
    ok_json = json.dumps({"result": "0", "msg": "签到成功", "remain_integral": 50, "total_integral": 200})
    assert "签到: 成功" in AutoTicket.format_result_text(ok_json, "签到")
    assert "剩余积分: 50" in AutoTicket.format_result_text(ok_json, "签到")

    done_json = json.dumps({"result": "1", "msg": "该积分规则当日已到积分上限次数"})
    assert AutoTicket.format_result_text(done_json, "签到") == "签到: 已完成（该积分规则当日已到积分上限次数）"

    fail_json = json.dumps({"result": "1", "msg": "参数异常"})
    assert AutoTicket.format_result_text(fail_json, "评论") == "评论: 失败 - 参数异常"

    assert AutoTicket.format_result_text("not-json", "查询") == "查询: 响应解析失败"


def test_extract_response_msg_and_exchange_success():
    outer = json.dumps({"result": "0", "msg": "兑换成功"})
    nested = json.dumps({"data2": json.dumps({"msg": "兑换成功"})})
    slow = json.dumps({"result": "1", "msg": "手慢啦，优惠券被抢光了"})

    assert AutoTicket.extract_response_msg(outer) == "兑换成功"
    assert AutoTicket.extract_response_msg(nested) == "兑换成功"
    assert AutoTicket.is_exchange_success(outer) is True
    assert AutoTicket.is_exchange_success(nested) is True
    assert AutoTicket.is_exchange_success(slow) is False
    assert AutoTicket.is_exchange_success("{bad") is False


def test_sync_time_offset_success_and_fallback(monkeypatch):
    fake_session = SimpleNamespace(
        post=lambda *args, **kwargs: SimpleNamespace(headers={"Date": "Sat, 05 Dec 2026 01:00:00 GMT"})
    )
    monkeypatch.setattr(AutoTicket, "_get_session", lambda: fake_session)
    monkeypatch.setattr(AutoTicket.time, "time", lambda: 1796432400.0)

    offset = AutoTicket.sync_time_offset()
    assert abs(offset) < 0.05

    failing_session = SimpleNamespace(post=lambda *args, **kwargs: (_ for _ in ()).throw(RuntimeError("network down")))
    monkeypatch.setattr(AutoTicket, "_get_session", lambda: failing_session)
    assert AutoTicket.sync_time_offset() == 0.0


def test_run_exchange_reports_grab_only_on_success(monkeypatch):
    reported = []
    monkeypatch.setattr(AutoTicket.stats_client, "report_grab", lambda ex_id, acc="": reported.append((ex_id, acc)))

    AutoTicket.set_thread_context(login_name="u1", user_id="uid1", ses_id="s1", exchange_id="10", log_cb=lambda _: None)
    try:
        success_data2 = _encrypt_like_server(json.dumps({"result": "0", "msg": "兑换成功"}))
        monkeypatch.setattr(
            AutoTicket,
            "_get_session",
            lambda: SimpleNamespace(post=lambda *a, **kw: SimpleNamespace(json=lambda: {"data2": success_data2})),
        )
        AutoTicket.run_exchange()
        assert reported == [("10", "uid1")]

        reported.clear()
        fail_data2 = _encrypt_like_server(json.dumps({"result": "1", "msg": "已抢完"}))
        monkeypatch.setattr(
            AutoTicket,
            "_get_session",
            lambda: SimpleNamespace(post=lambda *a, **kw: SimpleNamespace(json=lambda: {"data2": fail_data2})),
        )
        AutoTicket.run_exchange()
        assert reported == []
    finally:
        AutoTicket.clear_thread_context()


def test_update_checker_version_comparison():
    checker = updater.UpdateChecker("https://example.com/update.json")
    assert checker.is_newer_version("2.0.1", "2.0.0") is True
    assert checker.is_newer_version("2.1", "2.0.9") is True
    assert checker.is_newer_version("2.0.0", "2.0.0") is False
    assert checker.is_newer_version("1.9.9", "2.0.0") is False
    assert checker.is_newer_version("invalid", "2.0.0") is False


def test_stats_client_config_isolation_and_fail_silent(tmp_path, monkeypatch):
    cfg_file = tmp_path / "config.json"
    monkeypatch.setattr(stats_client, "CONFIG_FILE", str(cfg_file))
    monkeypatch.setattr(stats_client, "_loaded", False)
    monkeypatch.setattr(stats_client, "_client_id", "")
    monkeypatch.setattr(stats_client, "_api_base", "")
    monkeypatch.setattr(stats_client, "DEFAULT_API_BASE", "")

    cid = stats_client.get_client_id()
    assert len(cid) == 32
    assert json.loads(cfg_file.read_text(encoding="utf-8"))["client_id"] == cid

    scoped = stats_client.get_scoped_client_id("user@name!123")
    assert scoped.startswith(f"{cid}-")
    assert "@" not in scoped and "!" not in scoped
    assert len(scoped) <= 64

    # 未配置地址时静默关闭，且网络异常不抛出
    assert stats_client.is_enabled() is False
    assert stats_client.report_online("open", "u1") is None
    assert stats_client.fetch_stats() is None

    monkeypatch.setattr(stats_client, "_api_base", "https://example.invalid")
    monkeypatch.setattr(
        stats_client.requests,
        "post",
        lambda *a, **kw: (_ for _ in ()).throw(OSError("offline")),
    )
    assert stats_client.report_online("open", "u1") is None
