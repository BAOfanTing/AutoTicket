"""
updater.py - 自动更新检查、下载校验与自替换重启模块
对接 GitHub Releases，支持版本比较、流式下载、SHA256 校验及 Windows 冻结包原地替换重启。
"""

import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
from urllib.parse import urljoin, urlparse

import requests
from PyQt5.QtCore import QThread, pyqtSignal

from constants import get_config_path

# 默认版本号与更新检查源（CI 打包时可通过 _version.py 注入精确 Tag 版本）
DEFAULT_VERSION = "2.0.0"
GITHUB_REPO = "BAOfanTing/AutoTicket"
DEFAULT_UPDATE_URL = f"https://github.com/{GITHUB_REPO}/releases/latest/download/latest.json"
GITHUB_RELEASE_API_URL = f"https://api.github.com/repos/{GITHUB_REPO}/releases/latest"

_VERSION_RE = re.compile(
    r"^\s*v?(\d+(?:\.\d+)*)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?\s*$",
    re.IGNORECASE,
)
_SHA256_RE = re.compile(r"^[0-9a-fA-F]{64}$")
_SHA256_LINE_RE = re.compile(r"^\s*([0-9a-fA-F]{64})(?:\s+\*?(.+?))?\s*$")


def normalize_version(version_str):
    """标准化版本号字符串（去除首尾空白及前导 v/V）。"""
    raw = str(version_str or "").strip()
    if raw.lower().startswith("v"):
        return raw[1:].strip()
    return raw


def _load_current_version():
    """优先读取构建期注入的 _version.__version__，源码运行回退到 DEFAULT_VERSION。"""
    try:
        from _version import __version__ as injected_version

        normalized = normalize_version(injected_version)
        if normalized:
            return normalized
    except Exception:
        pass
    return DEFAULT_VERSION


CURRENT_VERSION = _load_current_version()


def is_frozen_app():
    """判断当前是否运行在 PyInstaller 打包后的可执行文件中。"""
    return bool(getattr(sys, "frozen", False))


def is_valid_http_url(url):
    """校验 URL 是否为合法的 http/https 地址。"""
    if not isinstance(url, str):
        return False
    parsed = urlparse(url.strip())
    return parsed.scheme in ("http", "https") and bool(parsed.netloc)


def get_update_url(config_path=None):
    """读取配置中的 update_url 覆盖项，未配置或无效时使用 DEFAULT_UPDATE_URL。"""
    cfg_file = config_path or get_config_path()
    try:
        with open(cfg_file, encoding="utf-8") as f:
            cfg = json.load(f)
        if isinstance(cfg, dict):
            override = str(cfg.get("update_url") or "").strip()
            if is_valid_http_url(override):
                return override
    except Exception:
        pass
    return DEFAULT_UPDATE_URL


def parse_version(version_str):
    """解析版本号为 (核心数字列表, 预发布段列表或 None)，格式非法返回 None。"""
    if not isinstance(version_str, str):
        return None
    match = _VERSION_RE.match(version_str)
    if not match:
        return None
    core_parts = [int(x) for x in match.group(1).split(".")]
    pre_raw = match.group(2)
    pre_parts = pre_raw.split(".") if pre_raw else None
    return core_parts, pre_parts


def compare_versions(version_a, version_b):
    """按 SemVer 规则比较两个版本号：a > b 返回 1，相等返回 0，a < b 返回 -1。"""
    parsed_a = parse_version(version_a)
    parsed_b = parse_version(version_b)
    if parsed_a is None or parsed_b is None:
        raise ValueError(f"无效版本号: {version_a!r} vs {version_b!r}")

    core_a, pre_a = parsed_a
    core_b, pre_b = parsed_b
    max_len = max(len(core_a), len(core_b))
    padded_a = core_a + [0] * (max_len - len(core_a))
    padded_b = core_b + [0] * (max_len - len(core_b))
    if padded_a != padded_b:
        return 1 if padded_a > padded_b else -1

    if pre_a is None and pre_b is None:
        return 0
    if pre_a is None:
        return 1
    if pre_b is None:
        return -1

    for seg_a, seg_b in zip(pre_a, pre_b):
        num_a, num_b = seg_a.isdigit(), seg_b.isdigit()
        if num_a and num_b:
            cmp_val = int(seg_a) - int(seg_b)
        elif num_a != num_b:
            cmp_val = -1 if num_a else 1
        else:
            cmp_val = 0 if seg_a == seg_b else (-1 if seg_a < seg_b else 1)
        if cmp_val != 0:
            return 1 if cmp_val > 0 else -1

    if len(pre_a) == len(pre_b):
        return 0
    return 1 if len(pre_a) > len(pre_b) else -1


def parse_sha256_text(text, filename="AutoTicket.exe"):
    """从 SHA256SUMS.txt 或纯哈希文本中提取合法的 64 位小写 SHA256。"""
    candidates = []
    target_name = os.path.basename(filename).lower()
    for line in str(text or "").splitlines():
        match = _SHA256_LINE_RE.match(line)
        if not match:
            continue
        digest = match.group(1).lower()
        name = (match.group(2) or "").strip()
        if name and os.path.basename(name).lower() == target_name:
            return digest
        candidates.append(digest)
    if len(candidates) == 1:
        return candidates[0]
    return ""


def _parse_github_release(data):
    """从 GitHub Releases API 响应提取版本、EXE 下载地址与 SHA256 校验信息。"""
    latest_version = normalize_version(data.get("tag_name") or data.get("name") or "")
    assets = data.get("assets") if isinstance(data.get("assets"), list) else []

    exe_asset = None
    sums_asset = None
    for asset in assets:
        if not isinstance(asset, dict):
            continue
        name = str(asset.get("name") or "").strip().lower()
        if name == "autoticket.exe" or (exe_asset is None and name.endswith(".exe")):
            exe_asset = asset
        elif name == "sha256sums.txt":
            sums_asset = asset

    download_url = ""
    sha256 = ""
    size = 0
    if exe_asset:
        raw_url = str(exe_asset.get("browser_download_url") or "").strip()
        if is_valid_http_url(raw_url):
            download_url = raw_url
        try:
            size = max(0, int(exe_asset.get("size") or 0))
        except (ValueError, TypeError):
            size = 0
        raw_digest = str(exe_asset.get("digest") or "").strip().lower()
        if raw_digest.startswith("sha256:"):
            raw_digest = raw_digest[7:].strip()
        if _SHA256_RE.match(raw_digest):
            sha256 = raw_digest

    sha256_url = ""
    if sums_asset:
        raw_sums_url = str(sums_asset.get("browser_download_url") or "").strip()
        if is_valid_http_url(raw_sums_url):
            sha256_url = raw_sums_url

    return {
        "latest_version": latest_version,
        "download_url": download_url,
        "sha256": sha256,
        "sha256_url": sha256_url,
        "size": size,
        "notes": str(data.get("body") or "").strip(),
        "force": bool(data.get("force", False)),
        "published_at": str(data.get("published_at") or "").strip(),
    }


def parse_update_manifest(payload, base_url=""):
    """解析更新清单响应，兼容 latest.json、GitHub Releases API 与 {code, msg, data} 结构。"""
    if not isinstance(payload, dict):
        raise ValueError("更新清单格式错误：顶层不是 JSON 对象")

    if "tag_name" in payload and isinstance(payload.get("assets"), list):
        return _parse_github_release(payload)

    if "code" in payload and "data" in payload:
        if payload.get("code") != 0:
            raise ValueError(str(payload.get("msg") or f"更新服务返回错误 code={payload.get('code')}"))
        data = payload.get("data")
        if not isinstance(data, dict):
            raise ValueError("更新清单格式错误：data 字段无效")
    else:
        data = payload

    latest_version = normalize_version(data.get("version") or data.get("tag_name") or "")
    raw_download = str(data.get("download_url") or data.get("url") or "").strip()
    if raw_download and base_url:
        raw_download = urljoin(base_url, raw_download)
    download_url = raw_download if is_valid_http_url(raw_download) else ""

    raw_sha256 = str(data.get("sha256") or data.get("checksum") or data.get("sha256sum") or "").strip().lower()
    sha256 = raw_sha256 if _SHA256_RE.match(raw_sha256) else ""

    raw_sha_url = str(data.get("sha256_url") or data.get("checksum_url") or "").strip()
    if raw_sha_url and base_url:
        raw_sha_url = urljoin(base_url, raw_sha_url)
    sha256_url = raw_sha_url if is_valid_http_url(raw_sha_url) else ""

    try:
        size = max(0, int(data.get("size") or 0))
    except (ValueError, TypeError):
        size = 0

    notes = str(
        data.get("notes") or data.get("changelog") or data.get("release_notes") or data.get("body") or ""
    ).strip()

    return {
        "latest_version": latest_version,
        "download_url": download_url,
        "sha256": sha256,
        "sha256_url": sha256_url,
        "size": size,
        "notes": notes,
        "force": bool(data.get("force", False)),
        "published_at": str(data.get("published_at") or "").strip(),
    }


class UpdateChecker(QThread):
    """
    更新检查线程：请求更新清单并解析版本、下载地址、SHA256 与更新日志。
    - sig_result(dict): 完整检查结果（含 ok/has_update/sha256/notes 等字段）
    - sig_update(bool, str, str, str): 兼容旧回调签名 (has_update, version, download_url, message)
    """
    sig_result = pyqtSignal(dict)
    sig_update = pyqtSignal(bool, str, str, str)

    def __init__(self, server_url=None, current_version=None, manual=False, parent=None):
        """初始化更新检查线程。"""
        super().__init__(parent)
        explicit = str(server_url or "").strip()
        resolved = explicit or get_update_url()
        self.server_url = resolved.strip()
        self._allow_api_fallback = (self.server_url == DEFAULT_UPDATE_URL)
        self.current_version = normalize_version(current_version or CURRENT_VERSION)
        self.manual = bool(manual)
        self._cancelled = False

    def cancel(self):
        """标记取消检查，避免关闭窗口后继续向 UI 发送信号。"""
        self._cancelled = True

    def _emit_result(self, payload):
        if self._cancelled:
            return
        self.sig_result.emit(payload)
        self.sig_update.emit(
            bool(payload.get("has_update")),
            str(payload.get("latest_version") or ""),
            str(payload.get("download_url") or ""),
            str(payload.get("message") or ""),
        )

    def _resolve_sha256(self, manifest):
        if manifest["sha256"] or not manifest["sha256_url"]:
            return manifest["sha256"]
        try:
            resp = requests.get(
                manifest["sha256_url"],
                headers={"Cache-Control": "no-cache", "User-Agent": f"AutoTicket/{self.current_version}"},
                timeout=(4, 6),
            )
            resp.raise_for_status()
            return parse_sha256_text(resp.text)
        except Exception:
            return ""

    def _fetch_json(self, url, use_cache_buster=True):
        headers = {
            "Cache-Control": "no-cache, no-store, must-revalidate",
            "Pragma": "no-cache",
            "Expires": "0",
            "Accept": "application/vnd.github+json, application/json",
            "User-Agent": f"AutoTicket/{self.current_version}",
        }
        params = {"t": int(time.time())} if use_cache_buster else None
        response = requests.get(url, params=params, headers=headers, timeout=(4, 6))
        response.raise_for_status()
        return response.json(), response.url or url

    def run(self):
        try:
            if not is_valid_http_url(self.server_url):
                raise ValueError(f"无效的更新检查地址: {self.server_url}")

            try:
                raw_json, final_url = self._fetch_json(self.server_url, use_cache_buster=True)
            except requests.exceptions.HTTPError as http_err:
                status = http_err.response.status_code if http_err.response is not None else 0
                if status == 404 and self._allow_api_fallback:
                    raw_json, final_url = self._fetch_json(GITHUB_RELEASE_API_URL, use_cache_buster=False)
                else:
                    raise
            manifest = parse_update_manifest(raw_json, base_url=final_url)
            latest_version = manifest["latest_version"]
            if parse_version(latest_version) is None:
                raise ValueError(f"服务端返回的版本号格式无效: {latest_version!r}")

            has_update = self.is_newer_version(latest_version, self.current_version)
            if has_update and not self._cancelled:
                manifest["sha256"] = self._resolve_sha256(manifest)

            result = {
                **manifest,
                "ok": True,
                "has_update": has_update,
                "current_version": self.current_version,
                "manual": self.manual,
                "message": "发现新版本" if has_update else "当前已是最新版本",
            }
            self._emit_result(result)
        except requests.exceptions.SSLError as e:
            self._emit_error(f"SSL 连接失败: {e}")
        except requests.exceptions.Timeout:
            self._emit_error("连接更新服务器超时，请稍后重试")
        except requests.exceptions.HTTPError as e:
            status = e.response.status_code if e.response is not None else 0
            if status == 404:
                self._emit_error("GitHub 仓库暂无已发布的 Release 版本")
            else:
                self._emit_error(f"更新服务器返回 HTTP {status}")
        except requests.exceptions.RequestException as e:
            self._emit_error(f"网络请求失败: {e}")
        except json.JSONDecodeError as e:
            self._emit_error(f"更新清单 JSON 解析失败: {e}")
        except Exception as e:
            self._emit_error(f"检查更新失败: {e}")

    def _emit_error(self, message):
        self._emit_result(
            {
                "ok": False,
                "has_update": False,
                "current_version": self.current_version,
                "latest_version": "",
                "download_url": "",
                "sha256": "",
                "sha256_url": "",
                "size": 0,
                "notes": "",
                "force": False,
                "published_at": "",
                "manual": self.manual,
                "message": message,
            }
        )

    def is_newer_version(self, latest_version, current_version):
        """比较版本号，判断服务器上是否有更新的版本。"""
        try:
            return compare_versions(latest_version, current_version) > 0
        except Exception:
            return False


class UpdateDownloader(QThread):
    """
    后台下载安装包并执行严格 SHA256 校验，通过后原子落盘为 <target>.new。
    """
    sig_progress = pyqtSignal(int, int)
    sig_stage = pyqtSignal(str)
    sig_finished = pyqtSignal(bool, str, str)

    def __init__(self, download_url, expected_sha256, target_exe=None, expected_size=0, parent=None):
        super().__init__(parent)
        self.download_url = str(download_url or "").strip()
        self.expected_sha256 = str(expected_sha256 or "").strip().lower()
        self.target_exe = os.path.abspath(target_exe or sys.executable)
        self.expected_size = max(0, int(expected_size or 0))
        self._cancelled = False

    def cancel(self):
        """请求取消当前下载。"""
        self._cancelled = True

    def run(self):
        tmp_path = self.target_exe + ".downloading"
        staged_path = self.target_exe + ".new"
        try:
            if not is_valid_http_url(self.download_url):
                raise ValueError("下载地址无效，必须是 http/https 链接")
            if not _SHA256_RE.match(self.expected_sha256):
                raise ValueError("更新清单缺少有效的 SHA256 校验值，已拒绝自动下载")

            parent_dir = os.path.dirname(self.target_exe)
            if parent_dir:
                os.makedirs(parent_dir, exist_ok=True)

            self.sig_stage.emit("正在连接下载服务器...")
            with requests.get(
                self.download_url,
                stream=True,
                headers={
                    "Cache-Control": "no-cache",
                    "User-Agent": f"AutoTicket/{CURRENT_VERSION}",
                },
                timeout=(8, 25),
                allow_redirects=True,
            ) as response:
                response.raise_for_status()
                try:
                    header_size = int(response.headers.get("Content-Length") or 0)
                except (ValueError, TypeError):
                    header_size = 0
                total_bytes = header_size or self.expected_size

                hasher = hashlib.sha256()
                downloaded = 0
                last_emit_ts = 0.0
                self.sig_stage.emit("正在下载更新包...")

                with open(tmp_path, "wb") as fh:
                    for chunk in response.iter_content(chunk_size=65536):
                        if self._cancelled:
                            self.sig_finished.emit(False, "", "已取消下载")
                            return
                        if not chunk:
                            continue
                        fh.write(chunk)
                        hasher.update(chunk)
                        downloaded += len(chunk)
                        now = time.monotonic()
                        if now - last_emit_ts >= 0.08 or (total_bytes and downloaded >= total_bytes):
                            self.sig_progress.emit(downloaded, total_bytes)
                            last_emit_ts = now

            if self._cancelled:
                self.sig_finished.emit(False, "", "已取消下载")
                return
            if downloaded <= 0:
                raise ValueError("下载文件为空")
            if header_size and downloaded != header_size:
                raise ValueError(f"下载不完整（预期 {header_size} 字节，实际 {downloaded} 字节）")
            if self.target_exe.lower().endswith(".exe"):
                with open(tmp_path, "rb") as fh:
                    if fh.read(2) != b"MZ":
                        raise ValueError("下载内容不是有效的 Windows 可执行文件")

            self.sig_progress.emit(downloaded, total_bytes or downloaded)
            self.sig_stage.emit("正在校验 SHA256 完整性...")
            actual_sha256 = hasher.hexdigest().lower()
            if actual_sha256 != self.expected_sha256:
                raise ValueError(
                    f"SHA256 校验失败（期望 {self.expected_sha256[:12]}...，实际 {actual_sha256[:12]}...）"
                )

            if os.path.exists(staged_path):
                os.remove(staged_path)
            os.replace(tmp_path, staged_path)
            self.sig_stage.emit("校验通过，准备替换并重启...")
            self.sig_finished.emit(True, staged_path, "下载并校验完成")
        except PermissionError:
            self.sig_finished.emit(False, "", "当前程序目录无写入权限，请移动程序目录或改用浏览器手动下载")
        except requests.exceptions.Timeout:
            self.sig_finished.emit(False, "", "下载超时，请检查网络后重试")
        except requests.exceptions.RequestException as e:
            self.sig_finished.emit(False, "", f"下载失败: {e}")
        except Exception as e:
            self.sig_finished.emit(False, "", str(e))
        finally:
            if os.path.exists(tmp_path):
                try:
                    os.remove(tmp_path)
                except Exception:
                    pass


def build_windows_updater_script():
    """生成纯 ASCII PowerShell 原地替换脚本，路径通过 UTF-16 参数传入以兼容中文和空格。"""
    return "\n".join(
        [
            "param(",
            "    [int]$ParentPid,",
            "    [string]$TargetExe,",
            "    [string]$StagedExe,",
            "    [string]$BackupExe,",
            "    [string]$LaunchTarget = '1'",
            ")",
            "$ErrorActionPreference = 'Stop'",
            "Remove-Item Env:_MEIPASS2 -ErrorAction SilentlyContinue",
            "Remove-Item Env:_PYI_ARCHIVE_FILE -ErrorAction SilentlyContinue",
            "if (-not (Test-Path -LiteralPath $StagedExe)) {",
            "    Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue",
            "    exit 1",
            "}",
            "if ($ParentPid -gt 0) {",
            "    for ($i = 0; $i -lt 50; $i++) {",
            "        if (-not (Get-Process -Id $ParentPid -ErrorAction SilentlyContinue)) { break }",
            "        Start-Sleep -Milliseconds 300",
            "    }",
            "}",
            "$replaced = $false",
            "for ($i = 0; $i -lt 50; $i++) {",
            "    try {",
            "        if (Test-Path -LiteralPath $TargetExe) {",
            "            if (Test-Path -LiteralPath $BackupExe) {",
            "                Remove-Item -LiteralPath $BackupExe -Force -ErrorAction SilentlyContinue",
            "            }",
            "            Move-Item -LiteralPath $TargetExe -Destination $BackupExe -Force",
            "        }",
            "        Move-Item -LiteralPath $StagedExe -Destination $TargetExe -Force",
            "        $replaced = $true",
            "        break",
            "    } catch {",
            "        if ((-not (Test-Path -LiteralPath $TargetExe)) -and (Test-Path -LiteralPath $BackupExe)) {",
            "            Move-Item -LiteralPath $BackupExe -Destination $TargetExe -Force -ErrorAction SilentlyContinue",
            "        }",
            "        Start-Sleep -Milliseconds 300",
            "    }",
            "}",
            "if ($replaced) {",
            "    Remove-Item -LiteralPath $BackupExe -Force -ErrorAction SilentlyContinue",
            "    if ($LaunchTarget -eq '1') {",
            "        $workDir = Split-Path -LiteralPath $TargetExe -Parent",
            "        Start-Process -FilePath $TargetExe -WorkingDirectory $workDir",
            "    }",
            "}",
            "Remove-Item -LiteralPath $PSCommandPath -Force -ErrorAction SilentlyContinue",
            "if ($replaced) { exit 0 } else { exit 2 }",
            "",
        ]
    )


def launch_windows_self_update(staged_exe, target_exe=None, pid=None, powershell_exe=None, launch_target=True):
    """启动独立 PowerShell 进程，在当前 EXE 退出后完成替换与重启。"""
    if os.name != "nt":
        return False, "自动替换重启仅支持 Windows 平台"

    staged_abs = os.path.abspath(staged_exe)
    if not os.path.isfile(staged_abs):
        return False, f"待更新文件不存在: {staged_abs}"

    target_abs = os.path.abspath(target_exe or sys.executable)
    backup_abs = target_abs + ".bak"
    wait_pid = os.getpid() if pid is None else int(pid)

    ps_bin = powershell_exe or shutil.which("powershell")
    if not ps_bin:
        candidate = os.path.join(
            os.environ.get("SystemRoot", r"C:\Windows"),
            "System32",
            "WindowsPowerShell",
            "v1.0",
            "powershell.exe",
        )
        if os.path.isfile(candidate):
            ps_bin = candidate
    if not ps_bin:
        return False, "未找到 powershell.exe，无法执行自动替换"

    fd, script_path = tempfile.mkstemp(prefix="autoticket_update_", suffix=".ps1")
    try:
        with os.fdopen(fd, "w", encoding="ascii") as fh:
            fh.write(build_windows_updater_script())
    except Exception as e:
        return False, f"写入更新脚本失败: {e}"

    clean_env = os.environ.copy()
    clean_env.pop("_MEIPASS2", None)
    clean_env.pop("_PYI_ARCHIVE_FILE", None)

    creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0) | getattr(subprocess, "CREATE_NEW_PROCESS_GROUP", 0)
    cmd = [
        ps_bin,
        "-NoProfile",
        "-ExecutionPolicy",
        "Bypass",
        "-WindowStyle",
        "Hidden",
        "-File",
        script_path,
        str(wait_pid),
        target_abs,
        staged_abs,
        backup_abs,
        "1" if launch_target else "0",
    ]
    try:
        proc = subprocess.Popen(cmd, env=clean_env, creationflags=creationflags, close_fds=True)
        return True, proc
    except Exception as e:
        try:
            os.remove(script_path)
        except Exception:
            pass
        return False, f"启动更新进程失败: {e}"


def cleanup_stale_update_files(target_exe=None):
    """清理历史更新残留的 .downloading / .new / .bak 临时文件（仅在冻结版或显式传参时执行）。"""
    if target_exe is None and not is_frozen_app():
        return
    base = os.path.abspath(target_exe or sys.executable)
    for suffix in (".downloading", ".new", ".bak"):
        path = base + suffix
        if os.path.exists(path):
            try:
                os.remove(path)
            except Exception:
                pass


def check_for_updates(server_url, callback):
    """兼容旧调用方式的更新检查便捷函数。"""
    def handle_result(has_update, latest_version, download_url, message):
        callback(has_update, latest_version, download_url, message)

    checker = UpdateChecker(server_url)
    checker.sig_update.connect(handle_result)
    checker.start()
    return checker


if __name__ == "__main__":
    print(f"AutoTicket version: {CURRENT_VERSION}, default update URL: {DEFAULT_UPDATE_URL}")

