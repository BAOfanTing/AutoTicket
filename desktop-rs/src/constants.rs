use std::path::{Path, PathBuf};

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

pub const DEFAULT_VERSION: &str = "2.0.1";
pub const CURRENT_VERSION: &str = match option_env!("AUTOTICKET_APP_VERSION") {
    Some(v) => v,
    None => DEFAULT_VERSION,
};

pub const GITHUB_REPO: &str = "BAOfanTing/AutoTicket";
pub const DEFAULT_UPDATE_URL: &str =
    "https://github.com/BAOfanTing/AutoTicket/releases/latest/download/latest.json";
pub const GITHUB_RELEASE_API_URL: &str =
    "https://api.github.com/repos/BAOfanTing/AutoTicket/releases/latest";
pub const SERVER_UPDATE_URL: &str =
    "https://autoticket.relx5th.space/downloads/latest.json";

pub const MAX_PROFILES: usize = 3;

/// Returns the application directory (directory containing the running executable).
pub fn get_app_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            return parent.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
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

/// Resolves the unified `config.json` path next to the executable, with dev fallback to repo root.
pub fn get_config_path() -> PathBuf {
    let app_dir = get_app_dir();
    let primary = app_dir.join("config.json");
    if primary.exists() {
        return primary;
    }

    if let Ok(exe) = std::env::current_exe() {
        if is_cargo_target_exe(&exe) {
            if let Ok(cwd) = std::env::current_dir() {
                let cwd_cfg = cwd.join("config.json");
                if cwd_cfg.exists() {
                    return cwd_cfg;
                }
                if let Some(parent) = cwd.parent() {
                    let parent_cfg = parent.join("config.json");
                    if parent_cfg.exists() {
                        return parent_cfg;
                    }
                }
            }
        }
    }

    primary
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
