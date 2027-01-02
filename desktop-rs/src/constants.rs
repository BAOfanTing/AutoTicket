use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const BASE_URL: &str = "https://app.hzgh.org.cn";
pub const QR_CODE_ENGINE_URL: &str = "https://hzcode.96225.com/hzcitizencodeengine/codeEngine/apply";

pub const CHANNEL: &str = "02";
pub const APP_VER_NO: &str = "3.1.7";
pub const DAILY_APP_VER_NO: &str = "3.1.4";

pub const EP_CAPTCHA: &str = "/unionApp/interf/front/U/U067";
pub const EP_LOGIN: &str = "/unionApp/interf/front/U/U004";
pub const EP_SMS_SEND: &str = "/unionApp/interf/front/SMS/SMS1";
pub const EP_SMS_LOGIN: &str = "/unionApp/interf/front/U/U065";
pub const EP_DAILY_LOGIN: &str = "/unionApp/interf/front/U/U042";
pub const EP_SIGNIN: &str = "/unionApp/interf/front/U/U042";
pub const EP_COMMENT: &str = "/unionApp/interf/front/AC/AC08";
pub const EP_QUERY: &str = "/unionApp/interf/front/U/U005";
pub const EP_EXCHANGE: &str = "/unionApp/interf/front/OL/OL41";
pub const EP_QR_TOKEN: &str = "/unionApp/interf/front/OL/OL82";
pub const EP_QR_VISIT: &str = "/unionApp/interf/front/OP/OP80";
pub const EP_SUBWAY_TICKETS: &str = "/unionApp/interf/front/OL/OL83";

pub const DEFAULT_STATS_API_BASE: &str = "https://www.relx5th.space";

pub const DEFAULT_VERSION: &str = "2.0.2";
pub const CURRENT_VERSION: &str = match option_env!("AUTOTICKET_APP_VERSION") {
    Some(v) => v,
    None => DEFAULT_VERSION,
};

/// Explicit opt-in for accepting invalid TLS certificates (`AUTOTICKET_INSECURE_TLS=1/true/yes`).
/// TLS certificate verification stays enabled by default.
pub fn insecure_tls_opt_in() -> bool {
    match std::env::var("AUTOTICKET_INSECURE_TLS") {
        Ok(value) => {
            let value = value.trim();
            value == "1" || value.eq_ignore_ascii_case("true") || value.eq_ignore_ascii_case("yes")
        }
        Err(_) => false,
    }
}

pub const GITHUB_REPO: &str = "BAOfanTing/AutoTicket";
pub const DEFAULT_UPDATE_URL: &str =
    "https://github.com/BAOfanTing/AutoTicket/releases/latest/download/latest.json";
pub const GITHUB_RELEASE_API_URL: &str =
    "https://api.github.com/repos/BAOfanTing/AutoTicket/releases/latest";
pub const SERVER_UPDATE_URL: &str =
    "https://autoticket.relx5th.space/downloads/latest.json";

pub const MAX_PROFILES: usize = 3;

static APP_DATA_DIR: OnceLock<PathBuf> = OnceLock::new();

/// Stores the application data directory resolved from Tauri's `app.path().app_data_dir()`.
pub fn set_app_data_dir(dir: PathBuf) {
    let _ = APP_DATA_DIR.set(dir);
}

/// Returns the platform application data directory (fallback for CLI smoke tests).
pub fn get_app_data_dir() -> PathBuf {
    if let Some(dir) = APP_DATA_DIR.get() {
        return dir.clone();
    }
    default_app_data_dir()
}

fn default_app_data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("AUTOTICKET_DATA_DIR") {
        let trimmed = dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(appdata) = std::env::var("APPDATA") {
            return PathBuf::from(appdata).join("com.baofanting.autoticket");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("com.baofanting.autoticket");
        }
    }
    #[cfg(all(unix, not(target_os = "macos"), not(target_os = "android")))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("com.baofanting.autoticket");
        }
        if let Ok(home) = std::env::var("HOME") {
            return PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("com.baofanting.autoticket");
        }
    }
    std::env::temp_dir().join("com.baofanting.autoticket")
}

/// Checks whether the executable appears to be running inside a Cargo build directory.
pub fn is_cargo_target_exe(exe_path: &Path) -> bool {
    let s = exe_path.to_string_lossy().to_lowercase();
    for pat in [
        "\\target\\debug",
        "\\target\\release",
        "/target/debug",
        "/target/release",
        "_target\\debug",
        "_target\\release",
        "_target/debug",
        "_target/release",
        "\\debug\\deps\\",
        "\\debug\\build\\",
        "/debug/deps/",
        "/debug/build/",
    ] {
        if s.contains(pat) {
            return true;
        }
    }
    false
}

/// Resolves the unified `config.json` path inside the application data directory.
pub fn get_config_path() -> PathBuf {
    get_app_data_dir().join("config.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_cargo_target_exe() {
        assert!(is_cargo_target_exe(Path::new(r"C:\proj\target\release\AutoTicket-rs.exe")));
        assert!(is_cargo_target_exe(Path::new(r"E:\Temp\autoticket_rs_target\debug\deps\foo.exe")));
        assert!(!is_cargo_target_exe(Path::new(r"C:\dist\AutoTicket-rs.exe")));
    }
}
