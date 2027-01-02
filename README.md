<div align="center">
  <img src="https://socialify.git.ci/BAOfanTing/AutoTicket/image?description=1&font=Inter&forks=1&language=1&name=1&owner=1&pattern=Plus&stargazers=1&theme=Dark" alt="AutoTicket" />
  <p>
    <strong>杭工e家 APP 自动化脚本</strong>
    <br />
    支持签到 · 评论 · 积分查询 · 优惠券定时兑换
  </p>
  <p>
    <a href="#-rust-桌面版"><img src="https://img.shields.io/badge/Rust-Tauri%20v2-orange?logo=rust" /></a>
    <a href="#-javascript-版本"><img src="https://img.shields.io/badge/Node.js-14%2B-green?logo=nodedotjs" /></a>
    <a href="#-微信小程序"><img src="https://img.shields.io/badge/WeChat-%E5%B0%8F%E7%A8%8B%E5%BA%8F-07c160?logo=wechat" /></a>
    <a href="#"><img src="https://img.shields.io/badge/%E5%B0%8F%E7%A8%8B%E5%BA%8F-e%E5%AE%B6AutoTicket-07c160" /></a>
    <a href="#"><img src="https://img.shields.io/badge/version-2.0.2-blue" /></a>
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
  - [Rust 桌面版](#-rust-桌面版)
  - [Android APK](#android-apk)
  - [JavaScript 版本](#-javascript-版本)
  - [微信小程序](#微信小程序)
- [项目结构](#-项目结构)
- [技术栈](#-技术栈)
- [更新日志](#-更新日志)
- [免责声明](#-免责声明)

---

## 📖 项目简介

AutoTicket 是一个针对 **杭工e家 APP** 的自动化脚本集合。通过对 APP 接口的逆向分析，实现了**登录**、**每日签到**、**评论**、**积分查询**和**优惠券定时兑换**等功能的自动化。

项目提供 **Rust 桌面端**（Tauri 图形界面，单文件 exe）、**Android 端**（Tauri APK）、**JavaScript**（命令行）和**微信小程序**四种形态，满足不同使用场景。

![1779259878375](image/README/1779259878375.png)

---

## 🎯 功能特性

| 功能              | Rust | JavaScript | 小程序 | 说明                        |
| ----------------- | ---- | ---------- | ------ | --------------------------- |
| ✅ 密码登录       | ✓    | ✗          | ✓      | 手机号 + 密码 + 图形验证码  |
| ✅ 短信验证码登录 | ✓    | ✗          | ✓      | 手机号 + 短信验证码         |
| ✅ 获取图形验证码 | ✓    | ✗          | ✓      | U067 接口                   |
| ✅ 每日签到       | ✓    | ✓          | ✓      | 自动 3 次签到               |
| ✅ 发表评论       | ✓    | ✓          | ✓      | 自动评论                    |
| ✅ 积分查询       | ✓    | ✓          | ✓      | 查询当前积分                |
| ✅ 定时兑换       | ✓    | ✓          | ✓      | 高精度定时并发抢券          |
| ✅ 图形界面       | ✓    | ✗          | ✓      | Tauri 桌面 UI / 小程序 UI   |
| ✅ 钉钉通知       | ✗    | ✓          | ✗      | 执行结果推送                |
| ✅ 绿色出行码     | ✓    | ✗          | ✓      | 乘车码展示                  |
| ✅ 地铁优惠券查询 | ✓    | ✗          | ✓      | 查询2/4/6元地铁券余量及详情 |
| ✅ 实时统计       | ✓    | ✗          | ✓      | 在线人数 / 各面额抢到数     |
| ✅ 多账号并发     | ✓    | ✗          | ✓      | 最多 3 个账号独立运行       |
| ✅ 自动更新       | ✓    | ✗          | ✗      | 多更新源、SHA256 校验与替换重启 |

---

## 🔄 版本对比

| 特性               | Rust 桌面版            | JavaScript 版  | 微信小程序     |
| ------------------ | ---------------------- | -------------- | -------------- |
| **界面**     | Tauri 原生桌面窗口     | 命令行         | 移动端 UI      |
| **操作难度** | ⭐ 简单                | ⭐⭐⭐ 中等    | ⭐⭐ 较简单    |
| **适用场景** | 个人电脑使用           | 服务器定时任务 | 手机端操作     |
| **登录方式** | 密码 / 短信            | 手动填 token   | 密码 / 短信    |
| **定时兑换** | ✓ 高精度波次支持       | ✓ 支持         | ✓ 支持         |
| **依赖环境** | 无需额外运行环境（单文件 exe） | Node.js 14+ | 微信开发者工具 |

---

## 🚀 快速开始

### Rust 桌面版

支持密码登录和短信验证码登录两种方式，打包为单个 `AutoTicket-rs.exe`，无需安装其他运行环境。

#### 方式一：下载 Release 可执行文件（推荐）

从 [GitHub Releases](https://github.com/BAOfanTing/AutoTicket/releases) 下载最新的 `AutoTicket-rs.exe`，双击运行即可。

#### 方式二：源码构建

前置依赖：Rust 工具链（建议 1.80+）、MSVC 构建工具、Windows 10/11 Edge WebView2 运行时。

```powershell
# 一键运行单元测试、编译 Release、冒烟测试并复制到 dist/AutoTicket-rs.exe
powershell -ExecutionPolicy Bypass -File desktop-rs/build.ps1
```

也可指定注入版本号：

```powershell
powershell -ExecutionPolicy Bypass -File desktop-rs/build.ps1 -Version 2.0.2
```

手动运行测试：

```powershell
cargo test --manifest-path desktop-rs/Cargo.toml
```

#### 使用流程

1. 点击 **登录** 按钮
2. 选择 **密码登录** 或 **短信验证码登录**
3. 输入手机号、图形验证码，完成登录
4. 登录成功后自动回填 `login_name` 和 `ses_id`
5. 设置兑换参数（抢票时间、运行次数、间隔、波次模式、提前量）
6. 点击 **启动** 等待定时执行

#### 发布流程

推送 `v*` 格式标签（如 `v2.0.2`）或在 GitHub Actions 中手动触发 `Release Windows EXE`，会自动注入版本号、运行 `cargo test`、构建 `dist/AutoTicket-rs.exe`、执行冒烟测试、生成 `SHA256SUMS.txt` 与 `latest.json` 并发布至 GitHub Releases；发版前在 `docs/release-notes/v<version>.md` 写更新说明（`latest.json` 的 `notes` 会优先使用它）；客户端支持服务器更新源 / GitHub 更新源切换，并完成应用内下载、SHA256 校验与自动替换重启。

---

### Android APK

Tauri v2 界面已适配 Android，与桌面端共用同一套登录、每日任务、绿色出行码及高精度抢券核心。

#### 下载安装

从 [GitHub Releases](https://github.com/BAOfanTing/AutoTicket/releases) 下载最新的 `AutoTicket-<版本号>-android.apk`（当前为 `AutoTicket-2.0.2-android.apk`），同页提供 `SHA256SUMS-android.txt` 校验文件。

- 包体仅包含 `arm64-v8a`，适用于 Android 7.0（API 24）及以上的 64 位手机
- 允许浏览器或文件管理器“安装未知来源应用”后安装
- 抢券任务运行期间建议保持应用在前台；Android 端会自动开启屏幕常亮，任务结束、熔断或手动停止后恢复，中签时触发短震动与横幅提示
- Android 端自动更新会打开对应 Release 下载链接，不再执行桌面端的替换重启

安装前可在 PowerShell 中校验 APK：

```powershell
Get-FileHash .\AutoTicket-2.0.2-android.apk -Algorithm SHA256
```

#### 云端与本地构建

推送 `v*` 标签或手动触发 `Release Android APK` 工作流会自动运行测试并构建 APK：配置 `ANDROID_KEYSTORE_BASE64`、`ANDROID_KEYSTORE_PASSWORD`、`ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD` 四个 Secrets 时构建签名 Release APK 并附加到对应 Release；未配置时自动降级为使用默认调试签名的可安装 Debug APK 并上传为 Artifact。

本地 JDK 17、Android SDK/NDK、Rust Android 目标配置及签名打包命令见 [docs/ANDROID_BUILD.md](docs/ANDROID_BUILD.md)。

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
├── .github/
│   └── workflows/
│       ├── ci.yml               # PR/Push 测试与自动构建 EXE
│       ├── release-exe.yml      # Tag 自动打包并发布 GitHub Release
│       └── release-android.yml  # Tag/手动触发构建并发布 Android APK
├── docs/
│   └── ANDROID_BUILD.md         # Android 本地环境、签名与打包说明
│
├── desktop-rs/                  # Rust + Tauri v2 桌面端与 Android 端（当前正式版本）
│   ├── Cargo.toml               # Rust 依赖与二进制配置
│   ├── build.ps1                # 一键测试、编译、冒烟测试与打包脚本
│   ├── build.rs                 # Tauri 构建脚本
│   ├── tauri.conf.json          # Tauri 应用配置
│   ├── capabilities/            # Tauri 权限配置
│   ├── frontend/                # 内嵌前端资源（HTML/CSS/JS）
│   ├── icons/                   # 应用图标
│   ├── README.md                # 桌面端说明
│   └── src/
│       ├── main.rs              # 程序入口
│       ├── lib.rs               # Tauri 命令注册与生命周期
│       ├── api.rs               # 业务接口封装
│       ├── config.rs            # 配置读写与多账号迁移
│       ├── constants.rs         # 常量、端点与版本信息
│       ├── crypto.rs            # RSA / 3DES / 签名与响应解密
│       ├── engine.rs            # 高精度抢券引擎
│       ├── engine/time_sync.rs  # 服务器时间同步
│       ├── engine/tests.rs      # 抢券引擎单元测试
│       ├── stats.rs             # 在线人数/抢票数统计上报
│       ├── updater.rs           # 自动更新检查、校验与替换重启
│       └── workers.rs           # 每日任务与登录流程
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

### Rust 桌面版

- **Rust** — 主开发语言
- **Tauri v2** — 桌面窗口与前后端桥接
- **tokio** — 异步运行时与高精度定时
- **reqwest** — HTTP 客户端（连接池预热、超时与代理）
- **rsa / des / cipher / sha2 / md-5** — 加解密与签名
- **serde / serde_json** — 配置与接口序列化

### JavaScript 版

- **Node.js 14+** — 运行环境
- **node-rsa / crypto** — 加密库

### 微信小程序

- **Vue 3** — 前端框架
- **uni-app** — 跨端框架
- **crypto-js / jsencrypt / jsrsasign** — 加密库

---

## 📜 更新日志

### v2.0.2 (2027-01-02)

- 抢券引擎：硬性最小间隔调整为 50ms（0.05s），默认运行间隔 0.1s，运行次数上限放宽至 50
- 优化波次：前 10 枪密集约 100ms 间隔（-50, 50, 150, …, 850ms），随后过渡 250ms/350ms 再长尾 500ms；RTT/提前量补偿不变
- 桌面端 / 小程序新增「波次模式：标准 / 优化」开关并持久化；优化模式禁用运行间隔输入且不参与拉长波次，标准模式按用户间隔（>=50ms）等间隔发射
- 抢票成功上报新增可选策略字段 `wave_mode`、`run_count`、`interval_ms`、`advance_ms`、`shot_index`、`rtt_ms`（不含任何账号身份信息，老服务端可忽略）
- 统计上报新增匿名平台标识 `platform`（`miniapp` / `desktop` / `android`），文档补充平台细分类字段与老服务端兼容说明
- 新增抢券运行日志采集与本地保存（桌面端 / Android / 小程序）：按任务隔离、原子写入、最多保留 20 条，记录真实校时/预热遥测、枪级诊断与阶段事件，敏感信息统一脱敏
- 运行日志支持用户确认后手动上传并展示 `upload_id` / 失败重试；服务端交付 `/api/v1/run-logs` 幂等上传、SQLite 存储与管理员鉴权查询方案（本次未部署线上）
- CLI 持续请求间隔可配置，默认 100ms、硬性下限 50ms；CLI 无波次策略/UI/统计上报能力
- 修复：小程序跨天残留的目标时间会导致立即发射全部波次，现规范化到下一个默认时间并在启动前拒绝过期时间
- 修复：`cancelled_before_send` 的 shot 不再记录实际发射时间（`actual_launch_unix_ms = null`）
- 合入 11 项中低优先级修复（统计开关、严格 TLS 默认校验与 `AUTOTICKET_INSECURE_TLS` 显式回退、更新清单、Android 构建、移动端与文档等）
- 版本号升级为 `2.0.2`

### v2.0.1 (2026-12-29)

- 实时统计看板的「今日最高在线峰值」调整为「今日访问人数」，按自然日对上报客户端去重
- 统计服务端新增 `visits_today` 字段，`peak_today` 保留兼容
- 小程序端同步统计字段与多账号心跳上报
- 版本号升级为 `2.0.1`

### v2.0.0 (2026-10-18)

- 桌面端统一为 **Rust + Tauri v2**，打包为单文件 `AutoTicket-rs.exe`
- 新增 **高精度抢券引擎**：跨秒边沿探测 + 最小 RTT 两阶段校时、单调时钟休眠/自旋发射、连接预热、报文预组装、前密后疏长尾波次与账号级即时熔断
- 新增 **实时统计**（桌面端 / 小程序）：在线人数与 2/4/6 元券抢到数
  - 服务端自建（独立统计服务 + SQLite），支持 nginx + HTTPS 反代
  - 在线人数为滑动窗口统计（2 分钟内有心跳才算在线），多账号各占一条记录
  - 抢票上报采用 `request_id` 幂等键，网络重试不会重复计数
  - 统计模块受服务端开关控制，可通过后台一键隐藏/显示
- **自动更新**：支持服务器更新源 / GitHub 更新源切换，有更新时在界面提示
- **登录界面重做**：竖向表单布局、验证码图片等比缩放、中文按钮、移除标题栏问号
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
- 精简桌面端界面

### v1.1.0 (2026-06-09)

- 新增 **剩余积分展示**（桌面端 / 小程序），登录后显示在用户名旁
- 运行次数限制为 1~20 次，运行间隔下限设为 0.15 秒
- 默认运行间隔调整为 0.2 秒
- 小程序新增《用户服务协议》及《隐私政策》，登录前需用户授权同意
- 小程序备案、发布、开发流程学习

### v1.0.9 (2026-05-20)

- 新增 **地铁优惠券查询** 展示（桌面端 / 小程序）
- 支持点击切换 2/4/6 元券类型查询
- 新增 **登录会话有效性检测**，失效自动清除并弹窗提示
- 主界面显示当前登录用户真实姓名
- 修复优惠券领取/过期时间显示问题
- 地铁码待实测

### v1.0.8 (2026-05-17)

- 新增 **绿色出行码** 功能（桌面端 / 小程序）
- 二维码改用 uQRCode 库渲染
- 小程序支持 绿色出行码

### v1.0.7 (2026-05-17)

- 新增 **短信验证码登录**（桌面端 / CLI / 小程序）
- 新增 `SMS/SMS1` 短信发送接口
- 新增 `U/U065` 短信验证码登录接口
- 登录页面增加密码 / 短信切换

### v1.0.6 (2026-02-13)

- 桌面端增加每日任务一键运行

### v1.0.5 (2026-02-03)

- 实测抢票功能正常
- 优化请求间隔参数

### v1.0.5 (2025-12-23)

- 调整抢票间隔为 0.5~1 秒
- 提高抢票成功率

---

## ⚠️ 免责声明

1. **学习用途**：本项目仅供学习和研究 API 逆向技术使用
2. **合规使用**：请遵守相关法律法规和杭工e家 APP 的使用条款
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
