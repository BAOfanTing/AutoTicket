"""
constants.py - 接口端点与通用常量定义
统一管理所有后端 API 端点地址，Python 各模块统一从此文件引用。
"""

import os
import sys

# 后端服务基础地址
BASE_URL = 'https://app.hzgh.org.cn'

# 接口端点映射（与小程序 constants.js 完全对齐）
ENDPOINTS = {
    'captcha': '/unionApp/interf/front/U/U067',
    'login': '/unionApp/interf/front/U/U004',
    'smsSend': '/unionApp/interf/front/SMS/SMS1',
    'smsLogin': '/unionApp/interf/front/U/U065',
    'dailyLogin': '/unionApp/interf/front/U/U042',
    'signin': '/unionApp/interf/front/U/U042',
    'comment': '/unionApp/interf/front/AC/AC08',
    'query': '/unionApp/interf/front/U/U005',
    'exchange': '/unionApp/interf/front/OL/OL41',
    'qrToken': '/unionApp/interf/front/OL/OL82',
    'qrVisit': '/unionApp/interf/front/OP/OP80',
    'subwayTickets': '/unionApp/interf/front/OL/OL83',
}


def get_app_dir():
    """返回应用持久化数据目录（打包后为可执行文件所在目录，源码运行为 desktop-py 目录）。"""
    if getattr(sys, "frozen", False):
        return os.path.dirname(os.path.abspath(sys.executable))
    return os.path.dirname(os.path.abspath(__file__))


def get_resource_path(*parts):
    """返回内置只读资源路径（兼容 PyInstaller --onefile 解压目录 sys._MEIPASS）。"""
    base_dir = getattr(sys, "_MEIPASS", os.path.dirname(os.path.abspath(__file__)))
    return os.path.join(base_dir, *parts)


def get_config_path():
    """返回统一配置文件路径，保证 gui.py 与 stats_client.py 读写同一份 config.json。"""
    app_dir = get_app_dir()
    primary_cfg = os.path.join(app_dir, "config.json")
    if getattr(sys, "frozen", False):
        return primary_cfg
    # 兼容目录重整前遗留在仓库根目录的旧 config.json
    legacy_cfg = os.path.join(os.path.dirname(app_dir), "config.json")
    if not os.path.exists(primary_cfg) and os.path.exists(legacy_cfg):
        return legacy_cfg
    return primary_cfg
