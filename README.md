<div align="center">
  <img src="https://socialify.git.ci/BAOfanTing/AutoTicket/image?description=1&font=Inter&forks=1&language=1&name=1&owner=1&pattern=Plus&stargazers=1&theme=Dark" alt="AutoTicket" />
  <p>
    <strong>e家 APP 自动化脚本</strong>
    <br />
    支持签到 · 评论 · 积分查询 · 优惠券定时兑换
  </p>
  <p>
    <a href="#-python-版本"><img src="https://img.shields.io/badge/Python-3.x-blue?logo=python" /></a>
    <a href="#-javascript-版本"><img src="https://img.shields.io/badge/Node.js-14%2B-green?logo=nodedotjs" /></a>
    <a href="#-微信小程序"><img src="https://img.shields.io/badge/WeChat-%E5%B0%8F%E7%A8%8B%E5%BA%8F-07c160?logo=wechat" /></a>
    <a href="#"><img src="https://img.shields.io/badge/%E5%B0%8F%E7%A8%8B%E5%BA%8F-e%E5%AE%B6AutoTicket-07c160" /></a>
    <a href="#"><img src="https://img.shields.io/badge/version-2.0.0-blue" /></a>
    <a href="https://t.me/+E-y4vr3ucyM0OTVl"><img src="https://img.shields.io/badge/Telegram-交流群-2ca5e0?logo=telegram" /></a>
    <a href="./LICENSE"><img src="https://img.shields.io/badge/license-MIT-yellow" /></a>
  </p>
</div>

---

## 📋 目录

- [项目简介](#-项目简介)
- [功能特性](#-功能特性)
- [版本对比](#-版本对比)
- [快速开始](#-快速开始)
  - [Python 版本](#python-版本)
  - [JavaScript 版本](#javascript-版本)
  - [微信小程序](#微信小程序)
- [项目结构](#-项目结构)
- [技术栈](#-技术栈)
- [更新日志](#-更新日志)
- [免责声明](#-免责声明)

---

## 📖 项目简介

AutoTicket 是一个针对 **e家 APP** 的自动化脚本集合。通过对 APP 接口的逆向分析，实现了**登录**、**每日签到**、**评论**、**积分查询**和**优惠券定时兑换**等功能的自动化。

项目提供 **Python**（图形界面）、**JavaScript**（命令行）和**微信小程序**三种形态，满足不同使用场景。

![1779259878375](image/README/1779259878375.png)

---

## 🎯 功能特性

| 功能              | Python | JavaScript | 小程序 | 说明                        |
| ----------------- | ------ | ---------- | ------ | --------------------------- |
| ✅ 密码登录       | ✓     | ✗         | ✓     | 手机号 + 密码 + 图形验证码  |
| ✅ 短信验证码登录 | ✓     | ✗         | ✓     | 手机号 + 短信验证码         |
| ✅ 获取图形验证码 | ✓     | ✗         | ✓     | U067 接口                   |
| ✅ 每日签到       | ✓     | ✓         | ✓     | 自动 3 次签到               |
| ✅ 发表评论       | ✓     | ✓         | ✓     | 自动评论                    |
| ✅ 积分查询       | ✓     | ✓         | ✓     | 查询当前积分                |
| ✅ 定时兑换       | ✓     | ✓         | ✓     | 指定时间并发抢券            |
| ✅ 图形界面       | ✓     | ✗         | ✓     | PyQt5 / 小程序 UI           |
| ✅ 钉钉通知       | ✗     | ✓         | ✗     | 执行结果推送                |
| ✅ 绿色出行码     | ✓     | ✗         | ✓     | 乘车码展示                  |
| ✅ 地铁优惠券查询 | ✓     | ✗         | ✓     | 查询2/4/6元地铁券余量及详情 |
| ✅ 实时统计       | ✓     | ✗         | ✓     | 在线人数 / 各面额抢到数     |
| ✅ 多账号并发     | ✓     | ✗         | ✓     | 最多 3 个账号独立运行       |
| ✅ 自动更新       | ✓     | ✗         | ✗     | 应用内下载、SHA256 校验与替换重启 |

---

## 🔄 版本对比

| 特性               | Python 版          | JavaScript 版  | 微信小程序     |
| ------------------ | ------------------ | -------------- | -------------- |
| **界面**     | PyQt5 桌面 GUI     | 命令行         | 移动端 UI      |
| **操作难度** | ⭐ 简单            | ⭐⭐⭐ 中等    | ⭐⭐ 较简单    |
| **适用场景** | 个人电脑使用       | 服务器定时任务 | 手机端操作     |
| **登录方式** | 密码 / 短信        | 手动填 token   | 密码 / 短信    |
| **定时兑换** | ✓ 支持            | ✓ 支持        | ✓ 支持        |
| **依赖环境** | Python 3.x + PyQt5 | Node.js 14+    | 微信开发者工具 |

---

## 🚀 快速开始

### Python 版本

支持密码登录和短信验证码登录两种方式。

#### 安装依赖

```bash
pip install -r desktop-py/requirements.txt
```

`desktop-py/requirements.txt` 内容：

```
requests>=2.31.0
pycryptodome>=3.20.0
PyQt5>=5.15.0
```

#### 方式一：下载 Release 可执行文件（推荐）

从 [GitHub Releases](https://github.com/BAOfanTing/AutoTicket/releases) 下载最新的 `AutoTicket.exe`，双击运行即可，无需安装 Python 环境。

#### 方式二：源码运行

```bash
pip install -r desktop-py/requirements.txt
python desktop-py/gui.py
```

1. 点击 **登录** 按钮
2. 选择 **密码登录** 或 **短信验证码登录**
3. 输入手机号、图形验证码，完成登录
4. 登录成功后自动回填 `login_name` 和 `ses_id`
5. 设置兑换参数（抢票时间、运行次数、间隔）
6. 点击 **启动** 等待定时执行

#### 方式三：命令行

```bash
python desktop-py/Login.py
```

1. 输入手机号，选择登录方式
2. 密码登录：输入密码 + 图形验证码
3. 短信登录：输入图形验证码 → 接收短信 → 输入验证码
4. 自动完成登录流程

#### 运行测试

```bash
pip install -r desktop-py/requirements-dev.txt
pytest -v
```

#### 自行打包为 exe

```bash
pip install -r desktop-py/requirements-dev.txt
pyinstaller --noconfirm --clean desktop-py/AutoTicket.spec
```

推送 `v*` 格式标签（如 `v2.0.1`）或在 GitHub Actions 中手动触发 `Release Windows EXE`，会自动注入版本号、运行 `pytest`、构建 `dist/AutoTicket.exe`、执行冒烟测试、生成 `SHA256SUMS.txt` 与 `latest.json` 并发布至 GitHub Releases；客户端直接从 GitHub Releases 检查新版本并完成应用内下载、SHA256 校验与自动替换重启。

---

### JavaScript 版本

适用于服务器部署和定时任务。

```bash
cd cli-js
npm install
```

编辑 `workflow_config.js` 配置 `login_name` 和 `ses_id`，然后运行：

```bash
# 完整工作流（签到→评论→查询积分）
node workflow_sigin.js

# 持续兑换脚本
node AutoTicket.js
```

钉钉通知配置请编辑 `dingtalk_config.js`。

---

### ~~微信小程序（e家AutoTicket）~~

~~小程序 **e家AutoTicket** ，还请低调使用,为爱发电~~。

使用 HBuilderX 打开 `mobile-uniapp` 目录，运行到微信开发者工具即可。

支持密码登录和短信验证码登录。登录前需阅读并同意《用户服务协议》及《隐私政策》，登录完成后可执行每日任务（签到、评论、积分查询），以及绿色出行码展示。

---

## 📁 项目结构

```
AutoTicket/
├── README.md                    # 本文档
├── LICENSE                      # MIT 许可证
├── pyproject.toml               # pytest 配置
├── .github/
│   └── workflows/
│       ├── ci.yml               # PR/Push 测试与自动构建 EXE
│       └── release-exe.yml      # Tag 自动打包并发布 GitHub Release
│
├── desktop-py/                  # Python 桌面端（PyQt5）
│   ├── AutoTicket.py            # 定时兑换与每日任务核心逻辑
│   ├── Login.py                 # 登录模块 - U067/U004/U065/SMS
│   ├── Decoder.py               # data2 解密工具
│   ├── constants.py             # 常量、端点与跨模式路径解析
│   ├── gui.py                   # 图形界面（PyQt5）
│   ├── updater.py               # 自动更新检查、SHA256 校验与替换重启模块
│   ├── stats_client.py          # 在线人数/抢票数统计上报模块
│   ├── requirements.txt         # 运行依赖
│   ├── requirements-dev.txt     # 开发/测试/打包依赖
│   ├── AutoTicket.spec          # PyInstaller 打包配置
│   ├── icon.ico                 # 程序图标
│   └── icons/                   # 界面图标资源
│
├── cli-js/                      # Node.js 命令行版本
│   ├── README.md
│   ├── AutoTicket.js            # 持续兑换脚本
│   ├── workflow_sigin.js        # 每日工作流脚本
│   ├── workflow_config.js       # 配置文件
│   ├── dingtalk_config.js       # 钉钉通知配置
│   ├── encrypt_rsa.js           # RSA + DESede 加密
│   ├── decrypt.js               # 响应解密
│   └── package.json             # Node.js 依赖清单
│
├── mobile-uniapp/               # 微信小程序 / uni-app 版本
│   ├── pages/
│   │   ├── login/login.vue      # 登录页面
│   │   ├── main/main.vue        # 主页面
│   │   ├── qrcode/qrcode.vue    # 绿色出行码页面
│   │   └── agreement/agreement.vue # 协议页面
│   └── src/
│       ├── services/
│       │   ├── authService.js   # 登录相关 API
│       │   ├── taskService.js   # 任务相关 API
│       │   ├── cryptoService.js # 加解密服务
│       │   ├── statsService.js  # 统计上报服务
│       │   ├── qrService.js     # 乘车码与地铁券 API
│       │   ├── constants.js     # 常量 & 端点
│       │   └── http.js          # HTTP 请求封装
│       └── utils/
│           ├── storage.js       # 本地存储
│           └── time.js          # 时间工具
│
├── tests/                       # pytest 单元测试与本地调试服务端
├── docs/                        # 技术笔记与接口对接文档
└── image/                       # README 文档图片
```

---

## 🧱 技术栈

### 加密体系

所有版本共用同一套加密体系（通过逆向 APP 获取）：

| 算法             | 用途                           |
| ---------------- | ------------------------------ |
| RSA (PKCS1_v1_5) | 加密 3DES 会话密钥             |
| 3DES (ECB/PKCS7) | 加密敏感字段（手机号、密码等） |
| SHA256withRSA    | 请求体签名                     |
| 3DES (CBC/PKCS7) | 解密响应 data2                 |

### Python 版

- **Python 3.x** — 主开发语言
- **PyQt5** — 图形界面框架
- **requests** — HTTP 客户端
- **pycryptodome** — 加密库

### JavaScript 版

- **Node.js 14+** — 运行环境
- **node-rsa / crypto** — 加密库

### 微信小程序

- **Vue 3** — 前端框架
- **uni-app** — 跨端框架
- **crypto-js / jsencrypt / jsrsasign** — 加密库

---

## 📜 更新日志

### v2.0.0 (2026-10-18)

- 新增 **实时统计**（Python GUI / 小程序）：在线人数与 2/4/6 元券抢到数
  - 服务端自建（Python + SQLite），支持 nginx + HTTPS 反代
  - 在线人数为滑动窗口统计（2 分钟内有心跳才算在线），多账号各占一条记录
  - 抢票上报采用 `request_id` 幂等键，网络重试不会重复计数
  - 统计模块受服务端开关控制，可通过后台一键隐藏/显示
- **登录界面重做**（Python）：竖向表单布局、验证码图片等比缩放、中文按钮、移除标题栏问号
- **多账号体验优化**
  - 启动时自动选中一个已登录账号，选中槽位显示蓝色边框 + 浅蓝底
  - 未登录时禁用「启动」「执行每日任务」，避免点了才弹错误框
- **每日任务判重优化**：当天已签到（接口返回「已到积分上限」）不再显示为失败，正确标记为已完成
- **修复**：登录/退出后焦点丢失导致快捷键失效
- **修复**：抢票数少算（并发抢到多张票时只上报 1 张）
- **修复**：短信验证码发送时 `phone` 变量未定义导致崩溃
- **修复**：运行日志与优惠券区域布局挤压
- 版本号升级为 `2.0.0`

### v1.1.1 (2026-08-01)

- 抢票时间与小程序版一致，改为使用 **服务器时间** 校准
- 启动时通过查询接口响应头 `Date` 字段同步服务器时间，并用请求往返时间的一半补偿网络延迟
- 服务器时间同步失败时自动回退到本地时间，不影响正常使用
- 精简python版本界面

### v1.1.0 (2026-06-09)

- 新增 **剩余积分展示**（Python GUI / 小程序），登录后显示在用户名旁
- 运行次数限制为 1~20 次，运行间隔下限设为 0.15 秒
- 默认运行间隔调整为 0.2 秒
- 小程序新增《用户服务协议》及《隐私政策》，登录前需用户授权同意
- 小程序备案、发布、开发流程学习

### v1.0.9 (2026-05-20)

- 新增 **地铁优惠券查询** 展示（Python GUI / 小程序）
- 支持点击切换 2/4/6 元券类型查询
- 新增 **登录会话有效性检测**，失效自动清除并弹窗提示
- 主界面显示当前登录用户真实姓名
- 修复优惠券领取/过期时间显示问题
- 地铁码待实测

### v1.0.8 (2026-05-17)

- 新增 **绿色出行码** 功能（Python GUI / 小程序）
- 二维码改用 uQRCode 库渲染
- 小程序支持 绿色出行码

### v1.0.7 (2026-05-17)

- 新增 **短信验证码登录**（Python GUI / CLI / 小程序）
- 新增 `SMS/SMS1` 短信发送接口
- 新增 `U/U065` 短信验证码登录接口
- 登录页面增加密码 / 短信切换

### v1.0.6 (2026-02-13)

- Python 版本增加每日任务一键运行

### v1.0.5 (2026-02-03)

- 实测抢票功能正常
- 优化请求间隔参数

### v1.0.5 (2025-12-23)

- 调整抢票间隔为 0.5~1 秒
- 提高抢票成功率

---

## ⚠️ 免责声明

1. **学习用途**：本项目仅供学习和研究 API 逆向技术使用
2. **合规使用**：请遵守相关法律法规和e家 APP 的使用条款
3. **使用风险**：因使用本软件造成的任何直接或间接后果，开发者不承担责任
4. **商业用途**：如他人将本项目用于商业用途或不当用途，由使用者自行承担责任
5. **开源协议**：本项目基于 **MIT License** 开源

---

<div align="center">
  <sub>Built with ❤️ by BAOfanTing</sub>
  <br />
  <a href="https://github.com/BAOfanTing/AutoTicket">GitHub</a>
  ·
  <a href="https://github.com/BAOfanTing/AutoTicket/issues">Issue</a>
  ·
  <a href="https://t.me/+E-y4vr3ucyM0OTVl">Telegram 交流群</a>
</div>
