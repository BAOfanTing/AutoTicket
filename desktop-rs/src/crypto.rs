use base64::{engine::general_purpose::STANDARD as BASE64, Engine as _};
use cipher::{block_padding::Pkcs7, BlockDecryptMut, BlockEncryptMut, KeyInit, KeyIvInit};
use des::TdesEde3;
use md5::{Digest as _, Md5};
use rand::Rng;
use rsa::{
    pkcs1::DecodeRsaPrivateKey,
    pkcs1v15::SigningKey,
    pkcs8::{DecodePrivateKey, DecodePublicKey},
    signature::{SignatureEncoding, Signer},
    Pkcs1v15Encrypt, RsaPrivateKey, RsaPublicKey,
};
use serde_json::{Map, Value};
use sha2::Sha256;

/// 【密钥1】用于 3DES 密钥传输加密的 RSA 公钥
pub const ENCRYPTION_PUBLIC_KEY_PEM: &str = "-----BEGIN PUBLIC KEY-----
MIGfMA0GCSqGSIb3DQEBAQUAA4GNADCBiQKBgQC7yWoQaojBBqKI2H0j4e8ZeX/n1yip6hxrxSVth5F5n1JJ/B3liPMdz6K1chNLFTAcbI7hTL9KkphP9yQ+bPYD68Ajrt/DFrW679Zi1CoeetHVrM4sF68lYarGXwnSlKloaPWnI4Ch9cSqIvIOInlpeJqYPlJ8ZJvGCmbQoM6bewIDAQAB
-----END PUBLIC KEY-----";

/// 【密钥2】用于请求数据 RSA 签名的私钥
pub const SIGNING_PRIVATE_KEY_PEM: &str = "-----BEGIN PRIVATE KEY-----
MIICeAIBADANBgkqhkiG9w0BAQEFAASCAmIwggJeAgEAAoGBAJ+C8Z9awsGU8DeB
pq47p+pVBgIxWr9epYE5lTrVwoTvOv7dOBTsNgYPgDqFLbU8eZsV26DOvgd4TC5t
ZUWF7WbAleOcxvwA143XTBpZEeDx6who8KiW1WBKUwkeEfXZvOWhN2d+8GlCjvJu
2J4yNGEXScQEIWb+ofE4Pd4yPkkzAgMBAAECgYB0Tzu18a0vEFX0c1JBm3g98w81
jB1aiz3tMzqwMuvqmLIQ4uegwfhGhQkAItoIW/dj8RU7dWS096+87sG4ZwaKCv/S
mT1CibqmSATrX6YNIFU4uXsZzMREJxmZi+V5AllT9DWBG5YjKgrGfWjL0Rq10Zvx
YMTdjO+SbqDIjVoc+QJBAOrMXRO6G349NpLvo1QPevxIykKNKhr5Qkjv4oVydoVo
HW6iMU30PhrBqBYla+K8W+xyeqrjd9ucDQFW/Z2+hD8CQQCt6jz4o7qadQM0giko
BsgWwp7teyZI/8ZH5htrKZwDJzUe6LuM9xjDeXAqqjNjQrDL7M+6T7ZwMmK3UN3b
oe4NAkEA6ioGabYh1TSXSNNVwG/v58twbA78/wm34aXb89rD+Shssflv0p7TkTuxt
uR7RBU2WAmT7PoOfyaSkdN/++IVYQJBAJ/klCvQc/YfkFPNO0N2gK0UP4N8zmUc
6tIdh6XNeocXm+oP9KaUYusMkghXtKkUnnDOBul28fdTC5kYOvD7fl0CQQDLIYfo
8MSMgcFkBH1wRUbhjVv31bk8+4G9a+h7UkLdLtch5qPsS7bsFCyszqEYjhYtQ278
Q20lSzaIsom0Q3ai
-----END PRIVATE KEY-----";

/// 【密钥3】签名盐值，拼接在待签名内容末尾
pub const SIGN_KEY_NEW: &str = "zSw3MLRV7VuwT!*G";

/// 解密服务端 `data2` 使用的 RSA 私钥
pub const DECRYPT_PRIVATE_KEY_PEM: &str = "-----BEGIN RSA PRIVATE KEY-----
MIICdQIBADANBgkqhkiG9w0BAQEFAASCAl8wggJbAgEAAoGBAIOBMtf2AIYQlrNy
/lVPHx4R/LKI+Vtk3bKmzID8vdVnh/4WA3lczqfejM10Xfy3sNe4l5EeQTvnDgUH
bIFK8FyJRpvypAmS9oyW6uwGTjZEu5Y6hsSxiGAOG5ZOlH8vOSfuaAkZ+iUlqifP
E3ZOmHkqGzmukg4wCRaPLx5ioq8zAgMBAAECgYAgLOVmx677HmXxBCrMbq57agU9
HZx9SyGfS4Zv7Ob5pvo0Jei1sgpyMlabEmTIp50iOu0CubdWU8MvYdCfldlXQLW7
cjk8N1NyGQLFd2fJ03a7gGWnwwEdPoNTpSHnB+mDL9l7MVjion5fLojzq9Pz1gMK
L01I2TfZBDL4m6EbgQJBAMfgrMKtj7f40GA3qp/y/9/eBCAu8PbtFmtATLMQRf4t
Ghjvn349x1b6FZj8RiaRBSrq0Owjrdo5TUxgfS7dz3MCQQCobdWk2SQhRlqEHfFE
ro/8ab6gn3GhBDzzKvNjhKr2MO6JWqs+Vr+/P9uYpA+G+rv74uVIGWhjuNtI5+/6
9DFBAkAJOQS/tuJ6yrBSwD7PQpcr7UKjeYcE3cu7ByyC1q1kHRCnNedWG+Omz8NP
W9Sg0vA6GrupKbxL5Xj7nTgpgXKhAkBIVlvioAvfaqrngUClAd//RZ9EtxYDVKGk
wnaj8E/Iyr04KsPPU0ypJBD5XsT4cOmZxho5PAhUhAlSJ6MvAf/BAkA64ieVhtQA
1KV0pSSEJMnbPlZe+yBYGTWLMaG2zL0kKEhIs2fIHbVhLFQ8TkO5oH+mhxuuXI5+
nVU2G0dqUl6D
-----END RSA PRIVATE KEY-----";

pub const NO_SIGN_KEYS: &[&str] = &[
    "answerContent",
    "surveyId",
    "content",
    "preContent",
    "img",
    "img1",
    "img2",
    "package",
    "codeUrl",
    "belong",
    "verCode",
];

const ALPHANUM: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

/// Generates a random alphanumeric string of length `n`.
pub fn rand_str(n: usize) -> String {
    let mut rng = rand::thread_rng();
    (0..n)
        .map(|_| {
            let idx = rng.gen_range(0..ALPHANUM.len());
            ALPHANUM[idx] as char
        })
        .collect()
}

/// Generates a random lowercase hex string of length `n`.
pub fn rand_hex(n: usize) -> String {
    const HEX: &[u8] = b"0123456789abcdef";
    let mut rng = rand::thread_rng();
    (0..n)
        .map(|_| {
            let idx = rng.gen_range(0..HEX.len());
            HEX[idx] as char
        })
        .collect()
}

/// Computes lowercase hex MD5 digest (used for U/U004 password hash).
pub fn md5_hex(text: &str) -> String {
    let mut hasher = Md5::new();
    hasher.update(text.as_bytes());
    hex::encode(hasher.finalize())
}

fn decode_pem_body(pem: &str) -> Result<Vec<u8>, String> {
    let b64: String = pem
        .lines()
        .map(str::trim)
        .filter(|line| !line.starts_with("-----") && !line.is_empty())
        .collect();
    BASE64
        .decode(b64.as_bytes())
        .map_err(|e| format!("PEM Base64 解码失败: {e}"))
}

/// Parses an RSA private key PEM regardless of whether its header says PKCS#1 or PKCS#8.
pub fn parse_rsa_private_key_pem(pem: &str) -> Result<RsaPrivateKey, String> {
    let der = decode_pem_body(pem)?;

    // Python PyCryptodome's RSA.importKey accepts PKCS#8 DER even under BEGIN RSA PRIVATE KEY.
    RsaPrivateKey::from_pkcs8_der(&der)
        .or_else(|_| RsaPrivateKey::from_pkcs1_der(&der))
        .map_err(|e| format!("RSA 私钥解析失败: {e}"))
}

/// Parses an RSA SPKI public key PEM without requiring strict 64-char RFC7468 line wrapping.
pub fn parse_rsa_public_key_pem(pem: &str) -> Result<RsaPublicKey, String> {
    let der = decode_pem_body(pem)?;
    RsaPublicKey::from_public_key_der(&der).map_err(|e| format!("RSA 公钥解析失败: {e}"))
}

/// Encrypts UTF-8 string with RSA PKCS#1 v1.5 public key and returns Base64 ciphertext.
pub fn rsa_encrypt(pub_pem: &str, plaintext: &str) -> Result<String, String> {
    let pub_key = parse_rsa_public_key_pem(pub_pem)?;
    rsa_encrypt_with_key(&pub_key, plaintext)
}

/// Encrypts with an already parsed RSA public key, avoiding PEM parsing on hot paths.
pub fn rsa_encrypt_with_key(pub_key: &RsaPublicKey, plaintext: &str) -> Result<String, String> {
    let mut rng = rand::thread_rng();
    let enc = pub_key
        .encrypt(&mut rng, Pkcs1v15Encrypt, plaintext.as_bytes())
        .map_err(|e| format!("RSA 加密失败: {e}"))?;
    Ok(BASE64.encode(enc))
}

/// Encrypts UTF-8 string using 24-byte key 3DES-ECB with PKCS7 padding, returning Base64.
pub fn des3_ecb_pkcs7_encrypt(key24: &str, plaintext: &str) -> Result<String, String> {
    let key_bytes = key24.as_bytes();
    if key_bytes.len() != 24 {
        return Err(format!("3DES 密钥长度必须为 24 字节，实际: {}", key_bytes.len()));
    }
    let encryptor = ecb::Encryptor::<TdesEde3>::new_from_slice(key_bytes)
        .map_err(|e| format!("初始化 3DES-ECB 失败: {e}"))?;
    let encrypted = encryptor.encrypt_padded_vec_mut::<Pkcs7>(plaintext.as_bytes());
    Ok(BASE64.encode(encrypted))
}

/// Signs `data_string` with SHA256withRSA (PKCS#1 v1.5), returning Base64 signature.
pub fn rsa_sha256_sign(private_key_pem: &str, data_string: &str) -> Result<String, String> {
    let priv_key = parse_rsa_private_key_pem(private_key_pem)?;
    let signing_key = SigningKey::<Sha256>::new(priv_key);
    rsa_sha256_sign_with_key(&signing_key, data_string)
}

/// Builds a reusable SHA256withRSA signer once for a long-lived engine context.
pub fn prepare_rsa_sha256_signer(
    private_key_pem: &str,
) -> Result<SigningKey<Sha256>, String> {
    Ok(SigningKey::<Sha256>::new(parse_rsa_private_key_pem(
        private_key_pem,
    )?))
}

/// Signs with a signer created by [`prepare_rsa_sha256_signer`].
pub fn rsa_sha256_sign_with_key(
    signing_key: &SigningKey<Sha256>,
    data_string: &str,
) -> Result<String, String> {
    let sig = signing_key
        .try_sign(data_string.as_bytes())
        .map_err(|e| format!("RSA 签名失败: {e}"))?;
    Ok(BASE64.encode(sig.to_bytes()))
}

/// Decrypts the server `data2` field: 172-char Base64 RSA ciphertext + Base64 3DES-CBC ciphertext.
pub fn decrypt_data2(data2: &str) -> Result<String, String> {
    let priv_key = parse_rsa_private_key_pem(DECRYPT_PRIVATE_KEY_PEM)?;
    decrypt_data2_with_key(&priv_key, data2)
}

/// Decrypts `data2` using an RSA private key parsed during engine initialization.
pub fn decrypt_data2_with_key(
    priv_key: &RsaPrivateKey,
    data2: &str,
) -> Result<String, String> {
    if data2.len() < 172 {
        return Err("data2 长度不足 172 字符".to_string());
    }
    let (rsa_enc, des_enc) = data2.split_at(172);
    let rsa_enc_bytes = BASE64
        .decode(rsa_enc.as_bytes())
        .map_err(|e| format!("data2 RSA 段 Base64 解码失败: {e}"))?;
    let des_enc_bytes = BASE64
        .decode(des_enc.as_bytes())
        .map_err(|e| format!("data2 3DES 段 Base64 解码失败: {e}"))?;

    let a_bytes = priv_key
        .decrypt(Pkcs1v15Encrypt, &rsa_enc_bytes)
        .map_err(|e| format!("data2 RSA 解密失败: {e}"))?;
    let a = String::from_utf8(a_bytes).map_err(|e| format!("data2 会话密钥非 UTF-8: {e}"))?;
    if a.len() < 8 {
        return Err("data2 解密出的会话密钥长度不足 8 字节".to_string());
    }

    let key_str = format!("HTt0Hzsu{a}");
    let key_bytes = key_str.as_bytes();
    if key_bytes.len() != 24 {
        return Err(format!("data2 3DES 密钥长度无效: {}", key_bytes.len()));
    }
    let iv_bytes = &a.as_bytes()[..8];

    let decryptor = cbc::Decryptor::<TdesEde3>::new_from_slices(key_bytes, iv_bytes)
        .map_err(|e| format!("初始化 3DES-CBC 失败: {e}"))?;
    let decrypted = decryptor
        .decrypt_padded_vec_mut::<Pkcs7>(&des_enc_bytes)
        .map_err(|e| format!("3DES-CBC 去填充解密失败: {e}"))?;

    String::from_utf8(decrypted).map_err(|e| format!("解密结果非 UTF-8: {e}"))
}

fn value_to_sign_string(val: &Value) -> String {
    match val {
        Value::Null => String::new(),
        Value::Bool(b) => if *b { "True" } else { "False" }.to_string(),
        Value::Number(n) => n.to_string(),
        Value::String(s) => s.clone(),
        Value::Array(_) | Value::Object(_) => val.to_string(),
    }
}

fn is_non_empty_value(val: &Value) -> bool {
    match val {
        Value::Null => false,
        Value::String(s) => !s.is_empty(),
        _ => true,
    }
}

/// Builds an encrypted & signed JSON payload preserving exact insertion order.
///
/// Mirrors Python `AutoTicket.py` / `Login.py` flow:
/// 1. Filter null/empty strings (keeping `0` numbers)
/// 2. Add `dec_key` = RSA-encrypted 24-char uppercase session key
/// 3. Encrypt fields listed in `encrypt_keys` with 3DES-ECB/PKCS7
/// 4. Concatenate values of keys not in `no_sign_keys` + `SIGN_KEY_NEW`, sign with SHA256withRSA
/// 5. Append `key` and `sign`
pub fn build_signed_payload(
    fields: Vec<(&str, Value)>,
    encrypt_keys: &[&str],
    no_sign_keys: &[&str],
) -> Result<Value, String> {
    let mut payload = Map::new();
    for (k, v) in fields {
        if is_non_empty_value(&v) {
            payload.insert(k.to_string(), v);
        }
    }

    let m = rand_str(24).to_uppercase();
    let dec_key = rsa_encrypt(ENCRYPTION_PUBLIC_KEY_PEM, &m)?;
    payload.insert("dec_key".to_string(), Value::String(dec_key));

    for &ek in encrypt_keys {
        if let Some(val) = payload.get(ek).cloned() {
            let plain = value_to_sign_string(&val);
            let enc = des3_ecb_pkcs7_encrypt(&m, &plain)?;
            payload.insert(ek.to_string(), Value::String(enc));
        }
    }

    let mut keys_for_sign = Vec::new();
    let mut values_concat = String::new();
    for (k, v) in &payload {
        if no_sign_keys.contains(&k.as_str()) {
            continue;
        }
        keys_for_sign.push(k.clone());
        values_concat.push_str(&value_to_sign_string(v));
    }

    let string_to_sign = format!("{values_concat}{SIGN_KEY_NEW}");
    let sign = rsa_sha256_sign(SIGNING_PRIVATE_KEY_PEM, &string_to_sign)?;

    payload.insert("key".to_string(), Value::String(keys_for_sign.join(",")));
    payload.insert("sign".to_string(), Value::String(sign));

    Ok(Value::Object(payload))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_decrypt_real_decoder_sample() {
        // Real data2 sample captured from the app.
        let sample = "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";
        let decrypted = decrypt_data2(sample).expect("should decrypt sample");
        let parsed: Value = serde_json::from_str(&decrypted).expect("valid JSON");
        assert!(parsed.is_object());
        assert!(parsed.get("result").is_some());
    }

    #[test]
    fn test_roundtrip_rsa_des3_and_payload_signing() {
        let payload = build_signed_payload(
            vec![
                ("channel", Value::String("02".to_string())),
                ("app_ver_no", Value::String("3.1.7".to_string())),
                ("timestamp", Value::Number(1700000000000_i64.into())),
                ("login_name", Value::String("13800138000".to_string())),
                ("user_id", Value::String("user_001".to_string())),
                ("ses_id", Value::String("ses_xyz".to_string())),
                ("exchange_id", Value::String("10".to_string())),
                ("empty_ignored", Value::String(String::new())),
                ("content", Value::String("好".to_string())),
            ],
            &["login_name", "user_id"],
            NO_SIGN_KEYS,
        )
        .expect("payload build");

        let obj = payload.as_object().unwrap();
        assert_eq!(obj.get("channel").unwrap(), "02");
        assert_eq!(obj.get("exchange_id").unwrap(), "10");
        assert_ne!(obj.get("login_name").unwrap(), "13800138000");
        assert_ne!(obj.get("user_id").unwrap(), "user_001");
        assert!(obj.get("empty_ignored").is_none());
        let signed_keys: Vec<&str> = obj.get("key").unwrap().as_str().unwrap().split(',').collect();
        assert!(!signed_keys.contains(&"sign"));
        assert!(!signed_keys.contains(&"key"));
        assert!(!signed_keys.contains(&"content"));
        assert!(signed_keys.contains(&"login_name"));
        assert!(signed_keys.contains(&"dec_key"));
    }

    #[test]
    fn test_encrypt_like_server_and_decrypt_data2() {
        // Mirror Python's _encrypt_like_server using DECRYPT_PRIVATE_KEY_PEM's public key
        let priv_key = parse_rsa_private_key_pem(DECRYPT_PRIVATE_KEY_PEM).unwrap();
        let pub_key = RsaPublicKey::from(&priv_key);
        let session_key_16 = "AbCdEfGh12345678";
        let mut rng = rand::thread_rng();
        let rsa_enc = pub_key
            .encrypt(&mut rng, Pkcs1v15Encrypt, session_key_16.as_bytes())
            .unwrap();
        let rsa_enc_b64 = BASE64.encode(rsa_enc);
        assert_eq!(rsa_enc_b64.len(), 172);

        let plaintext = r#"{"result":"0","msg":"兑换成功","remain_integral":88}"#;
        let key_str = format!("HTt0Hzsu{session_key_16}");
        let iv = &session_key_16.as_bytes()[..8];
        let enc = cbc::Encryptor::<TdesEde3>::new_from_slices(key_str.as_bytes(), iv)
            .unwrap()
            .encrypt_padded_vec_mut::<Pkcs7>(plaintext.as_bytes());
        let data2 = format!("{rsa_enc_b64}{}", BASE64.encode(enc));

        assert_eq!(decrypt_data2(&data2).unwrap(), plaintext);
    }

    #[test]
    fn test_md5_hash() {
        assert_eq!(md5_hex("123456"), "e10adc3949ba59abbe56e057f20f883e");
    }

    #[test]
    fn test_rsa_sha256_sign_verifies() {
        use rsa::pkcs1v15::{Signature, VerifyingKey};
        use rsa::signature::Verifier;
        let priv_key = parse_rsa_private_key_pem(SIGNING_PRIVATE_KEY_PEM).unwrap();
        let pub_key = RsaPublicKey::from(&priv_key);
        let msg = "023.1.7170000000000010zSw3MLRV7VuwT!*G";
        let sig_b64 = rsa_sha256_sign(SIGNING_PRIVATE_KEY_PEM, msg).unwrap();
        let sig_bytes = BASE64.decode(sig_b64).unwrap();
        let sig = Signature::try_from(sig_bytes.as_slice()).unwrap();
        let verifying_key = VerifyingKey::<Sha256>::new(pub_key);
        verifying_key.verify(msg.as_bytes(), &sig).unwrap();
    }
}
