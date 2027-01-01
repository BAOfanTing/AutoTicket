use httpdate::parse_http_date;
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CONTENT_TYPE, HOST, ORIGIN, REFERER, USER_AGENT};
use reqwest::Client;
use serde_json::Value;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::constants::{
    insecure_tls_opt_in, APP_VER_NO, BASE_URL, CHANNEL, DAILY_APP_VER_NO, EP_CAPTCHA, EP_COMMENT,
    EP_DAILY_LOGIN, EP_EXCHANGE, EP_LOGIN, EP_QR_TOKEN, EP_QR_VISIT, EP_QUERY, EP_SIGNIN,
    EP_SMS_LOGIN, EP_SMS_SEND, EP_SUBWAY_TICKETS, QR_CODE_ENGINE_URL,
};
use crate::crypto::{build_signed_payload, decrypt_data2, md5_hex, rand_hex, NO_SIGN_KEYS};

const ALREADY_DONE_KEYWORDS: &[&str] = &[
    "已到积分上限",
    "已达积分上限",
    "已签到",
    "重复签到",
    "已经签到",
    "今日已完成",
    "已经完成",
    "已评论",
];

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub fn build_hzgh_client() -> Result<Client, String> {
    let mut builder = Client::builder()
        .http1_only()
        .gzip(true)
        .deflate(true)
        .timeout(Duration::from_secs(15))
        .connect_timeout(Duration::from_secs(8));
    if insecure_tls_opt_in() {
        builder = builder.danger_accept_invalid_certs(true);
    }
    builder
        .build()
        .map_err(|e| format!("初始化 HTTP 客户端失败: {e}"))
}

fn webview_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(HOST, HeaderValue::from_static("app.hzgh.org.cn"));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json, text/plain, */*"));
    headers.insert(
        USER_AGENT,
        HeaderValue::from_static("Mozilla/5.0 (Linux; Android 9; SKW-A0 Build/PQ3A.190705.08061357; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/91.0.4472.114 Mobile Safari/537.36;unionApp;HZGH"),
    );
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json;charset=UTF-8"));
    headers.insert(ORIGIN, HeaderValue::from_static("https://app.hzgh.org.cn:8123"));
    headers.insert(
        "X-Requested-With",
        HeaderValue::from_static("com.zjte.hanggongefamily"),
    );
    headers.insert(REFERER, HeaderValue::from_static("https://app.hzgh.org.cn:8123/"));
    headers.insert(
        "Accept-Language",
        HeaderValue::from_static("zh-CN,zh;q=0.9,en-US;q=0.8,en;q=0.7"),
    );
    headers
}

fn app_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(HOST, HeaderValue::from_static("app.hzgh.org.cn"));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json, text/plain, */*"));
    headers.insert(USER_AGENT, HeaderValue::from_static("okhttp/3.4.2"));
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json;charset=UTF-8"));
    headers
}

fn qr_engine_headers(token: &str) -> Result<HeaderMap, String> {
    let mut headers = HeaderMap::new();
    headers.insert(HOST, HeaderValue::from_static("hzcode.96225.com"));
    headers.insert(ACCEPT, HeaderValue::from_static("application/json, text/plain, */*"));
    headers.insert(
        USER_AGENT,
        HeaderValue::from_static("Mozilla/5.0 (Linux; Android 12; 23113RKC6C Build/V417IR; wv) AppleWebKit/537.36 (KHTML, like Gecko) Version/4.0 Chrome/110.0.5481.154 Mobile Safari/537.36;unionApp;HZGH"),
    );
    headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json;charset=UTF-8"));
    headers.insert(ORIGIN, HeaderValue::from_static("https://hzcode.96225.com"));
    headers.insert(
        "X-Requested-With",
        HeaderValue::from_static("com.zjte.hanggongefamily"),
    );
    headers.insert(
        REFERER,
        HeaderValue::from_static("https://hzcode.96225.com/hzcitizencodeh5/"),
    );
    let token_val =
        HeaderValue::from_str(token).map_err(|e| format!("无效 token header: {e}"))?;
    headers.insert("token", token_val);
    Ok(headers)
}

async fn post_encrypted_raw(
    client: &Client,
    endpoint: &str,
    headers: HeaderMap,
    fields: Vec<(&str, Value)>,
    encrypt_keys: &[&str],
) -> Result<(Value, Option<String>, i64), String> {
    let payload = build_signed_payload(fields, encrypt_keys, NO_SIGN_KEYS)?;
    let url = format!("{BASE_URL}{endpoint}");
    let local_start = now_ms();
    let resp = client
        .post(&url)
        .headers(headers)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("请求失败: {e}"))?;
    let local_end = now_ms();
    let date_header = resp
        .headers()
        .get(reqwest::header::DATE)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let resp_json: Value = resp
        .json()
        .await
        .map_err(|e| format!("响应 JSON 解析失败: {e}"))?;
    Ok((resp_json, date_header, (local_end - local_start) / 2))
}

async fn post_and_decrypt(
    client: &Client,
    endpoint: &str,
    headers: HeaderMap,
    fields: Vec<(&str, Value)>,
    encrypt_keys: &[&str],
) -> Result<String, String> {
    let (resp_json, _, _) =
        post_encrypted_raw(client, endpoint, headers, fields, encrypt_keys).await?;
    let data2 = resp_json
        .get("data2")
        .and_then(Value::as_str)
        .ok_or_else(|| "响应中没有 data2 字段".to_string())?;
    decrypt_data2(data2)
}

async fn post_and_decrypt_json(
    client: &Client,
    endpoint: &str,
    headers: HeaderMap,
    fields: Vec<(&str, Value)>,
    encrypt_keys: &[&str],
) -> Result<Value, String> {
    let decrypted = post_and_decrypt(client, endpoint, headers, fields, encrypt_keys).await?;
    serde_json::from_str(&decrypted).map_err(|e| format!("解密 JSON 解析失败: {e}"))
}

/// Ensures captcha/QR base64 image has a `data:image/...;base64,` prefix for webview rendering.
pub fn normalize_image_data_url(raw: &str, default_mime: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("图片数据为空".to_string());
    }
    if trimmed.starts_with("data:image") {
        return Ok(trimmed.to_string());
    }
    Ok(format!("data:{default_mime};base64,{trimmed}"))
}

// ================= Login / QR / Coupon APIs =================

pub async fn get_captcha_u067(client: &Client) -> Result<Value, String> {
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(APP_VER_NO.to_string())),
        ("timestamp", Value::String(now_ms().to_string())),
        ("term_sys_ver", Value::String("12".to_string())),
        ("root", Value::String("0".to_string())),
        ("term_sys", Value::String("2".to_string())),
        ("model", Value::String("24031PN0DC".to_string())),
        ("term_id", Value::String("42e85afdd7e346e5".to_string())),
        ("trcode", Value::String("U/U067".to_string())),
    ];
    post_and_decrypt_json(client, EP_CAPTCHA, app_headers(), fields, &[]).await
}

pub async fn send_sms(
    client: &Client,
    img_uni_code: &str,
    phone: &str,
    img_auth_code: &str,
) -> Result<Value, String> {
    if img_uni_code.trim().is_empty() {
        return Err("验证码数据异常，缺少 imgUniCode。".to_string());
    }
    if phone.trim().is_empty() || img_auth_code.trim().is_empty() {
        return Err("手机号和图形验证码都必须填写。".to_string());
    }
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(APP_VER_NO.to_string())),
        ("timestamp", Value::String(now_ms().to_string())),
        ("term_sys_ver", Value::String("12".to_string())),
        ("root", Value::String("0".to_string())),
        ("term_sys", Value::String("2".to_string())),
        ("model", Value::String("24031PN0DC".to_string())),
        ("login_name", Value::String(phone.trim().to_string())),
        ("mobile", Value::String(phone.trim().to_string())),
        ("imgUniCode", Value::String(img_uni_code.to_string())),
        ("imgAuthCode", Value::String(img_auth_code.trim().to_string())),
        ("sms_type", Value::String("10".to_string())),
    ];
    post_and_decrypt_json(
        client,
        EP_SMS_SEND,
        app_headers(),
        fields,
        &["login_name", "mobile", "imgUniCode", "imgAuthCode"],
    )
    .await
}

pub async fn login_u065(client: &Client, phone: &str, auth_code: &str) -> Result<Value, String> {
    if phone.trim().is_empty() || auth_code.trim().is_empty() {
        return Err("手机号和短信验证码都必须填写。".to_string());
    }
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(APP_VER_NO.to_string())),
        ("timestamp", Value::String(now_ms().to_string())),
        ("term_sys_ver", Value::String("12".to_string())),
        ("root", Value::String("0".to_string())),
        ("term_sys", Value::String("2".to_string())),
        ("model", Value::String("24031PN0DC".to_string())),
        ("term_id", Value::String("42e85afdd7e346e5".to_string())),
        ("login_name", Value::String(phone.trim().to_string())),
        ("auth_code", Value::String(auth_code.trim().to_string())),
    ];
    post_and_decrypt_json(
        client,
        EP_SMS_LOGIN,
        app_headers(),
        fields,
        &["login_name", "auth_code"],
    )
    .await
}

pub async fn login_u004(
    client: &Client,
    img_uni_code: &str,
    phone: &str,
    password: &str,
    img_auth_code: &str,
) -> Result<Value, String> {
    if img_uni_code.trim().is_empty() {
        return Err("验证码数据异常，缺少 imgUniCode。".to_string());
    }
    if phone.trim().is_empty() || password.is_empty() || img_auth_code.trim().is_empty() {
        return Err("手机号、密码和验证码都必须填写。".to_string());
    }
    let password_md5 = md5_hex(password);
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(APP_VER_NO.to_string())),
        ("timestamp", Value::String(now_ms().to_string())),
        ("term_sys_ver", Value::String("12".to_string())),
        ("root", Value::String("0".to_string())),
        ("term_sys", Value::String("2".to_string())),
        ("model", Value::String("24031PN0DC".to_string())),
        ("term_id", Value::String("42e85afdd7e346e5".to_string())),
        ("login_name", Value::String(phone.trim().to_string())),
        ("pwd", Value::String(password_md5)),
        ("imgUniCode", Value::String(img_uni_code.to_string())),
        ("imgAuthCode", Value::String(img_auth_code.trim().to_string())),
    ];
    post_and_decrypt_json(
        client,
        EP_LOGIN,
        app_headers(),
        fields,
        &["login_name", "pwd", "imgUniCode", "imgAuthCode"],
    )
    .await
}

pub async fn query_user_info(
    client: &Client,
    login_name: &str,
    ses_id: &str,
) -> Option<Value> {
    if login_name.trim().is_empty() || ses_id.trim().is_empty() {
        return None;
    }
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(APP_VER_NO.to_string())),
        ("timestamp", Value::String(now_ms().to_string())),
        ("login_name", Value::String(login_name.to_string())),
        ("ses_id", Value::String(ses_id.to_string())),
    ];
    let data = post_and_decrypt_json(client, EP_QUERY, app_headers(), fields, &["login_name"])
        .await
        .ok()?;
    if data.get("result").and_then(Value::as_str) == Some("0") {
        Some(data)
    } else {
        None
    }
}

pub async fn get_qr_token(
    client: &Client,
    user_id_plain: &str,
    ses_id: &str,
) -> Result<Option<String>, String> {
    if user_id_plain.trim().is_empty() || ses_id.trim().is_empty() {
        return Err("user_id 和 ses_id 都必须填写。".to_string());
    }
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(APP_VER_NO.to_string())),
        ("timestamp", Value::String(now_ms().to_string())),
        ("user_id", Value::String(user_id_plain.to_string())),
        ("ses_id", Value::String(ses_id.to_string())),
    ];
    let data =
        post_and_decrypt_json(client, EP_QR_TOKEN, app_headers(), fields, &["user_id"]).await?;
    if data.get("result").and_then(Value::as_str) == Some("0") {
        Ok(data
            .get("data")
            .and_then(|d| d.get("token"))
            .and_then(Value::as_str)
            .map(|s| s.to_string()))
    } else {
        Ok(None)
    }
}

pub async fn record_qr_visit(client: &Client, user_id_plain: &str) -> bool {
    if user_id_plain.trim().is_empty() {
        return false;
    }
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(APP_VER_NO.to_string())),
        ("timestamp", Value::String(now_ms().to_string())),
        ("user_id", Value::String(user_id_plain.to_string())),
        ("icon_id", Value::String("92".to_string())),
        ("type", Value::String("2".to_string())),
    ];
    match post_encrypted_raw(client, EP_QR_VISIT, app_headers(), fields, &["user_id"]).await {
        Ok((resp, _, _)) => resp.get("result").and_then(Value::as_str) == Some("0"),
        Err(_) => false,
    }
}

pub async fn get_qr_code(client: &Client, token: &str) -> Result<Value, String> {
    if token.trim().is_empty() {
        return Err("token 不能为空。".to_string());
    }
    let global_seq = format!("2500{}", rand_hex(14));
    let payload = serde_json::json!({
        "latitude": Value::Null,
        "longitude": Value::Null,
        "version": "1.0.0",
        "isImage": "1",
        "timestamp": now_ms().to_string(),
        "globalSeq": global_seq
    });
    let headers = qr_engine_headers(token)?;
    let resp = client
        .post(QR_CODE_ENGINE_URL)
        .headers(headers)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("乘车码请求失败: {e}"))?;
    resp.json::<Value>()
        .await
        .map_err(|e| format!("乘车码响应解析失败: {e}"))
}

pub async fn get_subway_ticket_records(
    client: &Client,
    login_name: &str,
    ses_id: &str,
    award_type: &str,
) -> Result<Value, String> {
    if login_name.trim().is_empty() || ses_id.trim().is_empty() {
        return Err("login_name 和 ses_id 都必须填写。".to_string());
    }
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(APP_VER_NO.to_string())),
        ("timestamp", Value::String(now_ms().to_string())),
        ("login_name", Value::String(login_name.to_string())),
        ("user_id", Value::String(login_name.to_string())),
        ("ses_id", Value::String(ses_id.to_string())),
        ("use_state", Value::String("1".to_string())),
        ("award_type", Value::String(award_type.to_string())),
        ("page_size", Value::Number(10.into())),
        ("page_num", Value::Number(1.into())),
    ];
    post_and_decrypt_json(
        client,
        EP_SUBWAY_TICKETS,
        app_headers(),
        fields,
        &["login_name", "user_id"],
    )
    .await
}

// ================= Exchange & Daily Task APIs =================

pub async fn exchange_once(
    client: &Client,
    login_name: &str,
    user_id: &str,
    ses_id: &str,
    exchange_id: &str,
) -> Result<String, String> {
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(APP_VER_NO.to_string())),
        ("timestamp", Value::Number(now_ms().into())),
        ("login_name", Value::String(login_name.to_string())),
        ("user_id", Value::String(user_id.to_string())),
        ("ses_id", Value::String(ses_id.to_string())),
        ("exchange_id", Value::String(exchange_id.to_string())),
    ];
    post_and_decrypt(
        client,
        EP_EXCHANGE,
        webview_headers(),
        fields,
        &["login_name", "user_id"],
    )
    .await
}

pub async fn daily_task_login(
    client: &Client,
    login_name: &str,
    ses_id: &str,
) -> Result<String, String> {
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(DAILY_APP_VER_NO.to_string())),
        ("timestamp", Value::Number(now_ms().into())),
        ("login_name", Value::String(login_name.to_string())),
        ("ses_id", Value::String(ses_id.to_string())),
        ("type", Value::String("1".to_string())),
    ];
    post_and_decrypt(
        client,
        EP_DAILY_LOGIN,
        webview_headers(),
        fields,
        &["login_name", "user_id"],
    )
    .await
}

pub async fn daily_task_signin(
    client: &Client,
    login_name: &str,
    ses_id: &str,
) -> Result<String, String> {
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(DAILY_APP_VER_NO.to_string())),
        ("timestamp", Value::Number(now_ms().into())),
        ("login_name", Value::String(login_name.to_string())),
        ("ses_id", Value::String(ses_id.to_string())),
        ("type", Value::String("5".to_string())),
    ];
    post_and_decrypt(
        client,
        EP_SIGNIN,
        webview_headers(),
        fields,
        &["login_name", "user_id"],
    )
    .await
}

pub async fn daily_task_comment(
    client: &Client,
    login_name: &str,
    ses_id: &str,
) -> Result<String, String> {
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(DAILY_APP_VER_NO.to_string())),
        ("timestamp", Value::Number(now_ms().into())),
        ("login_name", Value::String(login_name.to_string())),
        ("ses_id", Value::String(ses_id.to_string())),
        ("related_id", Value::String("1232".to_string())),
        ("content_type", Value::String("1".to_string())),
        ("oper_type", Value::String("0".to_string())),
        ("suffix", Value::String("png".to_string())),
        ("content", Value::String("好".to_string())),
    ];
    post_and_decrypt(
        client,
        EP_COMMENT,
        webview_headers(),
        fields,
        &["login_name", "user_id"],
    )
    .await
}

pub async fn daily_task_query(
    client: &Client,
    login_name: &str,
    ses_id: &str,
) -> Result<String, String> {
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(DAILY_APP_VER_NO.to_string())),
        ("timestamp", Value::Number(now_ms().into())),
        ("login_name", Value::String(login_name.to_string())),
        ("ses_id", Value::String(ses_id.to_string())),
    ];
    post_and_decrypt(
        client,
        EP_QUERY,
        webview_headers(),
        fields,
        &["login_name", "user_id"],
    )
    .await
}

pub fn compute_offset_from_date_header(
    date_header: &str,
    latency_ms: i64,
    local_now_ms: i64,
) -> Result<f64, String> {
    let sys_time =
        parse_http_date(date_header).map_err(|e| format!("响应头 Date 解析失败: {e}"))?;
    let server_ms = sys_time
        .duration_since(UNIX_EPOCH)
        .map_err(|e| format!("时间转换失败: {e}"))?
        .as_millis() as i64;
    Ok(((server_ms + latency_ms) - local_now_ms) as f64 / 1000.0)
}

/// Synchronizes server clock via HTTP `Date` header and RTT/2 latency compensation.
pub async fn sync_time_offset(
    client: &Client,
    login_name: &str,
    ses_id: &str,
) -> Result<f64, String> {
    let fields = vec![
        ("channel", Value::String(CHANNEL.to_string())),
        ("app_ver_no", Value::String(DAILY_APP_VER_NO.to_string())),
        ("timestamp", Value::Number(now_ms().into())),
        ("login_name", Value::String(login_name.to_string())),
        ("ses_id", Value::String(ses_id.to_string())),
    ];
    let (_, date_header_opt, latency_ms) = post_encrypted_raw(
        client,
        EP_QUERY,
        webview_headers(),
        fields,
        &["login_name", "user_id"],
    )
    .await?;
    let date_header = date_header_opt.ok_or_else(|| "响应头缺少 Date 字段".to_string())?;
    compute_offset_from_date_header(&date_header, latency_ms, now_ms())
}

// ================= Business Logic Helpers =================

pub fn is_already_done_msg(msg: &str) -> bool {
    let trimmed = msg.trim();
    if trimmed.is_empty() {
        return false;
    }
    ALREADY_DONE_KEYWORDS.iter().any(|k| trimmed.contains(k))
}

fn json_field_as_string(v: &Value) -> String {
    match v {
        Value::Null => String::new(),
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

pub fn is_step_ok(step: Option<&Value>) -> bool {
    let Some(Value::Object(map)) = step else {
        return false;
    };
    if map.get("result").map(json_field_as_string).as_deref() == Some("0") {
        return true;
    }
    let msg = map.get("msg").map(json_field_as_string).unwrap_or_default();
    is_already_done_msg(&msg)
}

pub fn format_result_text(decrypted_json_str: &str, action: &str) -> String {
    let Ok(val) = serde_json::from_str::<Value>(decrypted_json_str) else {
        return format!("{action}: 响应解析失败");
    };
    let Some(map) = val.as_object() else {
        return format!("{action}: 响应格式异常");
    };
    let result = map.get("result").map(json_field_as_string).unwrap_or_default();
    let msg = map.get("msg").map(json_field_as_string).unwrap_or_default();

    if result == "0" {
        let mut parts = vec![format!("{action}: 成功")];
        if !msg.is_empty() {
            parts.push(format!("({msg})"));
        }
        if let Some(remain) = map.get("remain_integral") {
            if !remain.is_null() {
                parts.push(format!("剩余积分: {}", json_field_as_string(remain)));
                if let Some(total) = map.get("total_integral") {
                    if !total.is_null() {
                        parts.push(format!("总积分: {}", json_field_as_string(total)));
                    }
                }
            }
        }
        return parts.join("  ");
    }

    if is_already_done_msg(&msg) {
        return format!("{action}: 已完成（{msg}）");
    }

    if msg.is_empty() {
        format!("{action}: 失败")
    } else {
        format!("{action}: 失败 - {msg}")
    }
}

pub fn extract_response_msg(decrypted_json: &str) -> String {
    let Ok(Value::Object(map)) = serde_json::from_str::<Value>(decrypted_json) else {
        return String::new();
    };
    if let Some(m) = map.get("msg").map(json_field_as_string).filter(|s| !s.is_empty()) {
        return m;
    }
    if let Some(Value::String(inner)) = map.get("data2") {
        if let Ok(Value::Object(inner_map)) = serde_json::from_str::<Value>(inner) {
            if let Some(m) = inner_map
                .get("msg")
                .map(json_field_as_string)
                .filter(|s| !s.is_empty())
            {
                return m;
            }
        }
    }
    String::new()
}

pub fn is_exchange_success(decrypted_json: &str) -> bool {
    extract_response_msg(decrypted_json) == "兑换成功"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_already_done_and_step_ok() {
        assert!(is_already_done_msg("该积分规则当日已到积分上限次数"));
        assert!(!is_already_done_msg("余额不足"));
        assert!(!is_already_done_msg(""));

        assert!(is_step_ok(Some(&serde_json::json!({"result": "0", "msg": "ok"}))));
        assert!(is_step_ok(Some(&serde_json::json!({"result": "1", "msg": "今日已完成"}))));
        assert!(!is_step_ok(Some(&serde_json::json!({"result": "1", "msg": "系统错误"}))));
        assert!(!is_step_ok(None));
    }

    #[test]
    fn test_format_result_text_variants() {
        let ok_json = r#"{"result":"0","msg":"签到成功","remain_integral":50,"total_integral":200}"#;
        let ok_text = format_result_text(ok_json, "签到");
        assert!(ok_text.contains("签到: 成功"));
        assert!(ok_text.contains("剩余积分: 50"));

        let done_json = r#"{"result":"1","msg":"该积分规则当日已到积分上限次数"}"#;
        assert_eq!(
            format_result_text(done_json, "签到"),
            "签到: 已完成（该积分规则当日已到积分上限次数）"
        );

        let fail_json = r#"{"result":"1","msg":"参数异常"}"#;
        assert_eq!(format_result_text(fail_json, "评论"), "评论: 失败 - 参数异常");
        assert_eq!(format_result_text("not-json", "查询"), "查询: 响应解析失败");
    }

    #[test]
    fn test_extract_response_msg_and_exchange_success() {
        let outer = r#"{"result":"0","msg":"兑换成功"}"#;
        let nested = serde_json::json!({"data2": r#"{"msg":"兑换成功"}"#}).to_string();
        let slow = r#"{"result":"1","msg":"手慢啦，优惠券被抢光了"}"#;

        assert_eq!(extract_response_msg(outer), "兑换成功");
        assert_eq!(extract_response_msg(&nested), "兑换成功");
        assert!(is_exchange_success(outer));
        assert!(is_exchange_success(&nested));
        assert!(!is_exchange_success(slow));
        assert!(!is_exchange_success("{bad"));
    }

    #[test]
    fn test_http_date_offset_computation() {
        // Sat, 05 Dec 2026 01:00:00 GMT == 1796432400 seconds
        let offset = compute_offset_from_date_header(
            "Sat, 05 Dec 2026 01:00:00 GMT",
            25,
            1796432400 * 1000,
        )
        .unwrap();
        assert!((offset - 0.025).abs() < 0.001);
    }

    #[test]
    fn test_normalize_image_data_url() {
        assert_eq!(
            normalize_image_data_url("abc==", "image/jpeg").unwrap(),
            "data:image/jpeg;base64,abc=="
        );
        assert_eq!(
            normalize_image_data_url("data:image/png;base64,xyz==", "image/jpeg").unwrap(),
            "data:image/png;base64,xyz=="
        );
        assert!(normalize_image_data_url("   ", "image/jpeg").is_err());
    }
}
