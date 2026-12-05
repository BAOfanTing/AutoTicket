import base64
from concurrent.futures import ThreadPoolExecutor
import json

from Crypto.Cipher import DES3, PKCS1_v1_5
from Crypto.PublicKey import RSA
from Crypto.Util.Padding import pad
import pytest

import AutoTicket
import Decoder
import Login


def _encrypt_like_server(plaintext_json: str, session_key_16: str = "AbCdEfGh12345678") -> str:
    """使用仓库内置私钥对应的公钥加密测试 payload，模拟服务端返回的 data2。"""
    pub_key = RSA.importKey(AutoTicket.PRIVATE_KEY_PEM).publickey()
    rsa_cipher = PKCS1_v1_5.new(pub_key)
    rsa_enc_b64 = base64.b64encode(rsa_cipher.encrypt(session_key_16.encode("utf-8"))).decode("utf-8")
    assert len(rsa_enc_b64) == 172

    key = ("HTt0Hzsu" + session_key_16).encode("utf-8")
    iv = session_key_16[:8].encode("utf-8")
    des_cipher = DES3.new(key, DES3.MODE_CBC, iv)
    des_enc = des_cipher.encrypt(pad(plaintext_json.encode("utf-8"), DES3.block_size, style="pkcs7"))
    des_enc_b64 = base64.b64encode(des_enc).decode("utf-8")
    return rsa_enc_b64 + des_enc_b64


def test_decrypt_data2_consistent_across_modules():
    expected = json.dumps({"result": "0", "msg": "兑换成功", "remain_integral": 88}, ensure_ascii=False)
    data2 = _encrypt_like_server(expected)

    assert AutoTicket.decrypt_data2(data2) == expected
    assert Login.decrypt_data2(data2) == expected
    assert Decoder.decrypt_data2(data2) == expected


def test_build_payload_encrypts_sensitive_fields_and_signs():
    AutoTicket.set_thread_context(
        login_name="13800138000",
        user_id="user_001",
        ses_id="ses_xyz",
        exchange_id="10",
    )
    try:
        payload = AutoTicket.build_payload()
    finally:
        AutoTicket.clear_thread_context()

    assert payload["channel"] == AutoTicket.CHANNEL
    assert payload["app_ver_no"] == AutoTicket.APP_VER_NO
    assert payload["exchange_id"] == "10"
    assert payload["ses_id"] == "ses_xyz"
    assert payload["login_name"] != "13800138000"
    assert payload["user_id"] != "user_001"
    assert payload["dec_key"]
    assert payload["sign"]
    signed_keys = payload["key"].split(",")
    assert "sign" not in signed_keys
    assert "key" not in signed_keys
    assert "login_name" in signed_keys


def test_thread_context_isolation_for_multi_account():
    def worker(idx: int):
        AutoTicket.set_thread_context(
            login_name=f"user_{idx}",
            user_id=f"uid_{idx}",
            ses_id=f"ses_{idx}",
            exchange_id=str(9 + idx),
        )
        try:
            payload = AutoTicket.build_payload()
            return payload["ses_id"], payload["exchange_id"]
        finally:
            AutoTicket.clear_thread_context()

    with ThreadPoolExecutor(max_workers=3) as pool:
        results = list(pool.map(worker, [0, 1, 2]))

    assert results == [("ses_0", "9"), ("ses_1", "10"), ("ses_2", "11")]


def test_decode_captcha_image_handles_prefix_and_missing():
    raw_bytes = b"\xff\xd8\xff\xe0test-jpeg"
    b64 = base64.b64encode(raw_bytes).decode("ascii")

    assert Login.decode_captcha_image({"img": b64}) == raw_bytes
    assert Login.decode_captcha_image({"img": f"data:image/jpeg;base64,{b64}"}) == raw_bytes

    with pytest.raises(ValueError):
        Login.decode_captcha_image({})
