use serde::Serialize;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};
#[cfg(target_os = "android")]
use tauri::{plugin::PluginHandle, Manager};

#[cfg(target_os = "android")]
struct MobileBridge<R: Runtime>(PluginHandle<R>);

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    #[cfg(target_os = "android")]
    {
        Builder::new("autoticket-mobile")
            .setup(|app, api| {
                let handle = api.register_android_plugin(
                    "com.baofanting.autoticket",
                    "AutoTicketMobilePlugin",
                )?;
                app.manage(MobileBridge(handle));
                Ok(())
            })
            .build()
    }
    #[cfg(not(target_os = "android"))]
    {
        Builder::new("autoticket-mobile").build()
    }
}

#[cfg(target_os = "android")]
fn call<R: Runtime>(
    app: &AppHandle<R>,
    command: &str,
    payload: impl Serialize,
) -> Result<(), String> {
    let bridge = app
        .try_state::<MobileBridge<R>>()
        .ok_or_else(|| "Android 原生桥接尚未初始化".to_string())?;
    bridge
        .0
        .run_mobile_plugin::<serde_json::Value>(command, payload)
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[derive(Serialize)]
struct UrlPayload<'a> {
    url: &'a str,
}

#[derive(Serialize)]
struct EnabledPayload {
    enabled: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct VibratePayload {
    duration_ms: u64,
}

pub fn open_url<R: Runtime>(app: &AppHandle<R>, url: &str) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        call(app, "openUrl", UrlPayload { url })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, url);
        Err("当前移动平台暂不支持自动打开浏览器".to_string())
    }
}

pub fn set_keep_screen_on<R: Runtime>(app: &AppHandle<R>, enabled: bool) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        call(app, "setKeepScreenOn", EnabledPayload { enabled })
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, enabled);
        Err("当前移动平台暂不支持屏幕常亮控制".to_string())
    }
}

pub fn vibrate<R: Runtime>(app: &AppHandle<R>, duration_ms: u64) -> Result<(), String> {
    #[cfg(target_os = "android")]
    {
        call(
            app,
            "vibrate",
            VibratePayload {
                duration_ms: duration_ms.clamp(10, 1_000),
            },
        )
    }
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, duration_ms);
        Err("当前移动平台暂不支持震动".to_string())
    }
}
