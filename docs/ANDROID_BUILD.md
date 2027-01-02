# AutoTicket Android APK 构建说明

当前 Tauri v2 工程根目录为 `desktop-rs/`，Android 工程位于
`desktop-rs/gen/android/`。桌面端仍使用原有 `desktop-rs/build.ps1` 与 Windows
EXE 工作流，不受 Android 构建影响。

## 1. 本地环境（Windows）

需要以下工具：

- JDK 17（设置 `JAVA_HOME`，并确保 `java -version` 为 17）
- Android SDK（Platform Tools、Build Tools、对应平台；当前工程 `compileSdk = 37`）
- Android NDK（建议 `27.2.12479018`）
- Rust 工具链与 Android 目标
- Node.js 与 npm（工程通过 `desktop-rs/package.json` 固定 Tauri CLI 版本）

PowerShell 环境变量示例：

```powershell
$env:JAVA_HOME = "C:\Program Files\Eclipse Adoptium\jdk-17"
$env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk"
$env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
$env:NDK_HOME = "$env:ANDROID_HOME\ndk\27.2.12479018"
$env:Path = "$env:JAVA_HOME\bin;$env:Path"
```

使用 Android Studio SDK Manager 或 `sdkmanager` 安装所需组件，例如：

```powershell
& "$env:ANDROID_HOME\cmdline-tools\latest\bin\sdkmanager.bat" `
  "platform-tools" `
  "platforms;android-36" `
  "platforms;android-37.0" `
  "build-tools;36.0.0" `
  "build-tools;37.0.0" `
  "ndk;27.2.12479018"
```

安装 Rust Android 目标（Tauri 工程已生成，不需要重复 `android init`）：

```powershell
rustup target add aarch64-linux-android
```

安装项目内的 Tauri CLI：

```powershell
cd desktop-rs
npm install
```

## 2. 本地真机调试（Debug）

Debug 构建使用 Android 默认 debug 签名，无需配置 Release 密钥。Debug Manifest
允许明文 HTTP，便于连接本地 Mock 服务；Release 构建保持 `usesCleartextTraffic=false`。

```powershell
cd desktop-rs
npm run tauri -- android dev
```

只生成可安装 Debug APK：

```powershell
cd desktop-rs
npm run tauri -- android build --debug --apk --target aarch64
```

APK 输出位于 `desktop-rs/gen/android/app/build/outputs/apk/` 下对应构建目录。

## 3. 生成 Release 签名证书

密钥文件与 `keystore.properties` 均不得提交到 Git。示例：

```powershell
New-Item -ItemType Directory -Force -Path "$env:USERPROFILE\android-keys" | Out-Null
keytool -genkeypair -v `
  -keystore "$env:USERPROFILE\android-keys\autoticket-release.jks" `
  -alias autoticket `
  -keyalg RSA -keysize 2048 -validity 10000
```

`build.gradle.kts` 会按以下优先级读取签名信息：

1. 环境变量：`ANDROID_KEYSTORE_PATH`、`ANDROID_KEYSTORE_PASSWORD`、
   `ANDROID_KEY_ALIAS`、`ANDROID_KEY_PASSWORD`
2. `desktop-rs/gen/android/keystore.properties`（已加入 `.gitignore`）

`keystore.properties` 示例：

```properties
storeFile=C:/Users/<you>/android-keys/autoticket-release.jks
storePassword=<你的密钥库密码>
keyAlias=autoticket
keyPassword=<你的密钥密码>
```

也可以使用环境变量：

```powershell
$env:ANDROID_KEYSTORE_PATH = "$env:USERPROFILE\android-keys\autoticket-release.jks"
$env:ANDROID_KEYSTORE_PASSWORD = "<keystore 密码>"
$env:ANDROID_KEY_ALIAS = "autoticket"
$env:ANDROID_KEY_PASSWORD = "<key 密码>"
```

未配置签名时不会回退到任何硬编码密码；Release 构建不会自动生成或泄露密钥。

## 4. 生成 Release APK

```powershell
cd desktop-rs
$env:AUTOTICKET_VERSION = "2.0.2"
npm run tauri -- android build --apk --target aarch64
```

GitHub Actions 的 `release-android.yml` 会在配置完整签名 Secrets 时构建签名 Release
APK；未配置时自动降级为 Debug APK，并在 Summary 中给出提示。

## 5. 本机检查项

如果本机未安装 Android SDK/NDK，至少可先执行：

```powershell
cargo check --manifest-path desktop-rs/Cargo.toml
cargo test --manifest-path desktop-rs/Cargo.toml
node --check desktop-rs/frontend/app.js
```

待安装 SDK/NDK 后，再执行 `aarch64-linux-android` 的 `android build --debug --apk`
并完成真机安装验证。
