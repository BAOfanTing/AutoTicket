# AutoTicket Rust 桌面版 (`desktop-rs`)

基于 **Rust + Tauri v2** 的 AutoTicket 正式桌面端，将静态前端资源与图标内嵌为单个原生 Windows 可执行文件 `dist/AutoTicket-rs.exe`。

## 核心特性

- **多账号并发（最多 3 个槽位）**：每个账号独立运行定时抢券与每日任务，日志按账号归属隔离
- **完整加解密内核**：纯 Rust 实现 RSA (`PKCS1_v1_5`)、3DES (`ECB/CBC PKCS7`)、`SHA256withRSA` 与 `MD5`
- **密码 / 短信双模式登录**：支持 `U067` 图形验证码获取、`SMS/SMS1` 短信发送、`U004` 密码登录与 `U065` 短信登录
- **高精度抢券引擎**：`U005` 优先毫秒时间戳，否则以 50~80ms 跨秒边沿探测 + 最小 RTT 两阶段校时；单调时钟休眠/自旋混合发射，支持 RTT 提前量、标准/优化波次模式与前后排班（硬性最小间隔 50ms，默认间隔 0.1s，次数上限 50；优化模式前 10 枪约 100ms 间隔、-50ms 起发，随后 250/350ms 过渡再 500ms 长尾）、T-5s 连接预热、T-2s 密钥/报文预组装、并发在途上限与账号级即时熔断
- **绿色出行码 & 地铁优惠券**：`OL82` / `OP80` / `hzcode.96225.com` / `OL83` 完整集成，支持 2/4/6 元券切换查询
- **实时统计看板**：支持在线人数、2/4/6 元券抢票上报（`request_id` 幂等重试，可选携带波次/次数/间隔/提前量/枪序/RTT 策略字段且不包含身份信息）及服务端开关控制
- **自动更新**：支持服务器更新源 / GitHub 更新源切换、`latest.json` / GitHub Releases API 版本检查、流式下载、PE 头与 SHA256 校验及 Windows 自替换重启
- **配置兼容**：沿用统一 `config.json` 结构（含旧版单账号迁移与损坏文件 `.corrupt` 备份）

## 本地开发与打包

### 前置依赖

- Rust 工具链（`rustc` / `cargo`，建议 1.80+）
- Windows 10/11 Edge WebView2 运行时（系统通常已预装）
- MSVC 构建工具（`x86_64-pc-windows-msvc`）

### 一键测试并打包到 `dist/AutoTicket-rs.exe`

```powershell
powershell -ExecutionPolicy Bypass -File desktop-rs/build.ps1
```

也可指定注入版本号：

```powershell
powershell -ExecutionPolicy Bypass -File desktop-rs/build.ps1 -Version 2.0.2
```

### 手动运行测试

```powershell
cd desktop-rs
cargo test
```

> 说明：若仓库位于 OneDrive 同步目录下，Windows 云文件过滤驱动可能拦截在同步目录内生成的 `build.rs` 子进程。`desktop-rs/build.ps1` 会自动将 `CARGO_TARGET_DIR` 切至 `%TEMP%\autoticket_rs_target` 以规避该问题。

> TLS：桌面端默认严格校验 HTTPS 证书。如仅在受信任的本地代理/抓包环境需要临时兼容自签名证书，可显式设置环境变量 `AUTOTICKET_INSECURE_TLS=1`（默认不启用）。
