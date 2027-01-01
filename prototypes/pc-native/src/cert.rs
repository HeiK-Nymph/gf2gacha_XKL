use crate::exchange;
use chrono::{Datelike, TimeZone, Utc};
use rcgen::{
    BasicConstraints, Certificate, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa,
    KeyPair, KeyUsagePurpose, SerialNumber,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::Command;
use std::time::SystemTime;
use x509_parser::prelude::*;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub struct Authority {
    pub cn: String,
    #[allow(dead_code)]
    pub cert: Certificate,
    pub key: KeyPair,
    pub cert_der: Vec<u8>,
    #[allow(dead_code)]
    pub valid_from: String,
    #[allow(dead_code)]
    pub valid_to: String,
}

pub struct CertInfo {
    pub cn: String,
    pub valid_from: String,
    #[allow(dead_code)]
    pub valid_to: String,
}

fn serial() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let q = nanos ^ (nanos >> 32) ^ (std::process::id() as u64) << 16;
    (q & 0x7fff_ffff_ffff_ffff).max(1)
}

fn ymd(dt: chrono::DateTime<Utc>) -> ::time::OffsetDateTime {
    rcgen::date_time_ymd(dt.year(), dt.month() as u8, dt.day() as u8)
}

fn push_len(out: &mut Vec<u8>, len: usize) {
    if len < 128 {
        out.push(len as u8);
    } else if len < 256 {
        out.push(0x81);
        out.push(len as u8);
    } else {
        out.push(0x82);
        out.push((len >> 8) as u8);
        out.push(len as u8);
    }
}

fn wrap_pkcs8_rsa(pkcs1: &[u8]) -> Vec<u8> {
    let alg = [
        0x30, 0x0d, 0x06, 0x09, 0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01, 0x05,
        0x00,
    ];
    let mut body = vec![0x02, 0x01, 0x00];
    body.extend_from_slice(&alg);
    body.push(0x04);
    push_len(&mut body, pkcs1.len());
    body.extend_from_slice(pkcs1);
    let mut out = vec![0x30];
    push_len(&mut out, body.len());
    out.extend(body);
    out
}

fn convert_pem_key(key_pem: &str) -> Result<KeyPair, String> {
    if let Ok(key) = KeyPair::from_pem(key_pem) {
        return Ok(key);
    }
    let block = ::pem::parse(key_pem).map_err(|e| format!("解析私钥失败: {e}"))?;
    if block.tag() == "RSA PRIVATE KEY" {
        let der = wrap_pkcs8_rsa(block.contents());
        let pkcs8 = PrivatePkcs8KeyDer::from(der);
        return KeyPair::from_pkcs8_der_and_sign_algo(&pkcs8, &rcgen::PKCS_RSA_SHA256)
            .map_err(|e| format!("解析 RSA 私钥失败: {e}"));
    }
    Err("私钥格式不支持".into())
}

fn cert_meta(der: &[u8]) -> Result<(String, String, String, Vec<u8>), String> {
    let (_, cert) = X509Certificate::from_der(der).map_err(|e| format!("解析证书失败: {e}"))?;
    let cn = cert
        .subject()
        .iter_common_name()
        .next()
        .and_then(|a| a.as_str().ok())
        .unwrap_or("")
        .to_owned();
    let fmt = |ts: i64| {
        Utc.timestamp_opt(ts, 0)
            .single()
            .map(|d| d.format("%Y-%m-%d %H:%M:%S UTC").to_string())
            .unwrap_or_default()
    };
    Ok((
        cn,
        fmt(cert.validity().not_before.timestamp()),
        fmt(cert.validity().not_after.timestamp()),
        cert.public_key().raw.to_vec(),
    ))
}

fn load_existing(dir: &Path) -> Result<Authority, String> {
    let bundle_path = dir.join("mitmproxy-ca.pem");
    let bundle = fs::read_to_string(&bundle_path).map_err(|e| format!("读取 CA 证书失败: {e}"))?;
    let blocks = ::pem::parse_many(&bundle).map_err(|e| format!("解析 CA 文件失败: {e}"))?;
    let key_block = blocks
        .iter()
        .find(|b| {
            matches!(
                b.tag(),
                "PRIVATE KEY" | "RSA PRIVATE KEY" | "EC PRIVATE KEY"
            )
        })
        .ok_or("CA 文件中缺少私钥")?;
    let key_pem = ::pem::encode(key_block);
    let key = convert_pem_key(&key_pem)?;
    let cert_path = dir.join("mitmproxy-ca-cert.pem");
    let cert_pem = if cert_path.is_file() {
        fs::read_to_string(&cert_path).map_err(|e| format!("读取 CA 证书失败: {e}"))?
    } else {
        let cert_block = blocks
            .iter()
            .find(|b| b.tag() == "CERTIFICATE")
            .ok_or("CA 文件中缺少证书")?;
        ::pem::encode(cert_block)
    };
    let cert_block = ::pem::parse(&cert_pem).map_err(|e| format!("解析 CA 证书失败: {e}"))?;
    let cert_der = cert_block.contents().to_vec();
    let (cn, valid_from, valid_to, spki) = cert_meta(&cert_der)?;
    let key_spki = key.public_key_der();
    if key_spki != spki {
        return Err("CA 证书与私钥不匹配，已保留原文件未覆盖".into());
    }
    let params = CertificateParams::from_ca_cert_pem(&cert_pem)
        .map_err(|e| format!("解析 CA 证书参数失败: {e}"))?;
    let params2 = CertificateParams::from_ca_cert_pem(&cert_pem)
        .map_err(|e| format!("解析 CA 证书参数失败: {e}"))?;
    let cert = params2
        .self_signed(&key)
        .map_err(|e| format!("构造 CA 签发器失败: {e}"))?;
    let _ = params;
    Ok(Authority {
        cn,
        cert,
        key,
        cert_der,
        valid_from,
        valid_to,
    })
}

fn generate(dir: &Path) -> Result<Authority, String> {
    let now = Utc::now();
    let mut params =
        CertificateParams::new(Vec::<String>::new()).map_err(|e| format!("创建 CA 失败: {e}"))?;
    let tag = format!("{:08X}", (serial() & 0xffff_ffff) as u32);
    let cn = format!("gf2gacha_XKL_CA_{tag}");
    params
        .distinguished_name
        .push(DnType::CountryName, "CN");
    params
        .distinguished_name
        .push(DnType::StateOrProvinceName, "Beijing");
    params
        .distinguished_name
        .push(DnType::LocalityName, "Beijing");
    params
        .distinguished_name
        .push(DnType::OrganizationName, "GF2Gacha_XKL");
    params
        .distinguished_name
        .push(DnType::CommonName, cn.clone());
    params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params.not_before = ymd(now - chrono::Duration::days(1));
    params.not_after = ymd(now + chrono::Duration::days(3650));
    params.serial_number = Some(SerialNumber::from(serial()));
    let key = KeyPair::generate().map_err(|e| format!("生成 CA 密钥失败: {e}"))?;
    let cert = params
        .self_signed(&key)
        .map_err(|e| format!("签发 CA 证书失败: {e}"))?;
    let cert_pem = cert.pem();
    let cert_der = cert.der().to_vec();
    let (_, valid_from, valid_to) = {
        let (meta_cn, from, to, _) = cert_meta(&cert_der)?;
        (meta_cn, from, to)
    };
    let bundle = format!("{}{}", key.serialize_pem(), cert_pem);
    fs::create_dir_all(dir).map_err(|e| format!("创建证书目录失败: {e}"))?;
    exchange::atomic(&dir.join("mitmproxy-ca.pem"), bundle.as_bytes())
        .map_err(|e| format!("写入 CA 失败: {e}"))?;
    exchange::atomic(&dir.join("mitmproxy-ca-cert.pem"), cert_pem.as_bytes())
        .map_err(|e| format!("写入 CA 证书失败: {e}"))?;
    exchange::atomic(&dir.join("mitmproxy-ca-cert.cer"), &cert_der)
        .map_err(|e| format!("写入 CA 证书失败: {e}"))?;
    Ok(Authority {
        cn,
        cert,
        key,
        cert_der,
        valid_from,
        valid_to,
    })
}

fn copy_legacy_files(legacy: &Path, dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(|e| format!("创建证书目录失败: {e}"))?;
    for name in [
        "mitmproxy-ca.pem",
        "mitmproxy-ca-cert.pem",
        "mitmproxy-ca-cert.cer",
        "mitmproxy-ca-cert.p12",
    ] {
        let source = legacy.join(name);
        let target = dir.join(name);
        if source.is_file() && !target.exists() {
            let bytes = fs::read(&source).map_err(|e| format!("读取旧 CA 失败: {e}"))?;
            exchange::atomic(&target, &bytes).map_err(|e| format!("复制旧 CA 失败: {e}"))?;
        }
    }
    Ok(())
}

/// Reuse existing CA (document directory first, then legacy install certs);
/// never overwrite a mismatched CA. Generate a user CA only when none exists.
pub fn ensure_certificate(dir: &Path, legacy: &[std::path::PathBuf]) -> Result<Authority, String> {
    if dir.exists() {
        let meta = fs::symlink_metadata(dir).map_err(|e| e.to_string())?;
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return Err("证书目录不能为链接".into());
        }
    }
    if dir.join("mitmproxy-ca.pem").is_file() {
        let authority = load_existing(dir)?;
        if !dir.join("mitmproxy-ca-cert.cer").is_file() {
            exchange::atomic(&dir.join("mitmproxy-ca-cert.cer"), &authority.cert_der)
                .map_err(|e| format!("写入 CA 证书失败: {e}"))?;
        }
        return Ok(authority);
    }
    for old in legacy {
        if old.join("mitmproxy-ca.pem").is_file() {
            let authority = load_existing(old)?;
            copy_legacy_files(old, dir)?;
            return Ok(authority);
        }
    }
    if dir.exists() && dir.join("mitmproxy-ca-cert.cer").is_file() {
        return Err("证书文件不完整，已保留原文件未覆盖".into());
    }
    generate(dir)
}

pub fn certificate_info(dir: &Path) -> Result<CertInfo, String> {
    let cer = dir.join("mitmproxy-ca-cert.cer");
    let der = if cer.is_file() {
        fs::read(&cer).map_err(|e| format!("读取证书失败: {e}"))?
    } else {
        let pem_text = fs::read_to_string(dir.join("mitmproxy-ca-cert.pem"))
            .map_err(|_| "证书尚未生成".to_string())?;
        let block = ::pem::parse(&pem_text).map_err(|e| format!("解析证书失败: {e}"))?;
        block.contents().to_vec()
    };
    let (cn, valid_from, valid_to, _) = cert_meta(&der)?;
    if cn.is_empty() {
        return Err("无法读取证书信息".into());
    }
    Ok(CertInfo {
        cn,
        valid_from,
        valid_to,
    })
}

pub fn is_installed(cn: &str) -> bool {
    let output = Command::new("certutil")
        .args(["-user", "-store", "Root", cn])
        .creation_flags(CREATE_NO_WINDOW)
        .output();
    match output {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            out.status.success() && (stdout.contains(cn) || stderr.contains(cn))
        }
        Err(_) => false,
    }
}

pub fn install_certificate(cer_path: &Path) -> bool {
    Command::new("certutil")
        .args(["-user", "-addstore", "Root"])
        .arg(cer_path)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

pub fn uninstall_certificate(cn: &str) -> bool {
    Command::new("certutil")
        .args(["-user", "-delstore", "Root", cn])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

impl Authority {
    pub fn leaf(
        &self,
        host: &str,
    ) -> Result<(Vec<CertificateDer<'static>>, PrivateKeyDer<'static>), String> {
        let now = Utc::now();
        let mut params =
            CertificateParams::new(vec![host.to_owned()]).map_err(|e| format!("创建叶证书失败: {e}"))?;
        params.distinguished_name.push(DnType::CommonName, host);
        params.is_ca = IsCa::NoCa;
        params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.not_before = ymd(now - chrono::Duration::days(1));
        params.not_after = ymd(now + chrono::Duration::days(825));
        params.serial_number = Some(SerialNumber::from(serial()));
        let leaf_key = KeyPair::generate().map_err(|e| format!("生成叶密钥失败: {e}"))?;
        let cert = params
            .signed_by(&leaf_key, &self.cert, &self.key)
            .map_err(|e| format!("签发叶证书失败: {e}"))?;
        let der = cert.der().clone();
        let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der()));
        Ok((vec![der], key_der))
    }
}

#[test]
fn cert_generate_reload_and_leaf() {
    let root = std::env::temp_dir().join(format!(
        "xkl-cert-{}-{}",
        std::process::id(),
        chrono::Utc::now().timestamp_millis()
    ));
    let dir = root.join("certs");
    let authority = ensure_certificate(&dir, &[]).unwrap();
    assert!(authority.cn.starts_with("gf2gacha_XKL_CA_"));
    assert!(dir.join("mitmproxy-ca.pem").is_file());
    assert!(dir.join("mitmproxy-ca-cert.cer").is_file());
    let info = certificate_info(&dir).unwrap();
    assert_eq!(info.cn, authority.cn);
    let reloaded = ensure_certificate(&dir, &[]).unwrap();
    assert_eq!(reloaded.cn, authority.cn);
    assert_eq!(reloaded.cert_der, authority.cert_der);
    let (chain, key) = reloaded.leaf("gf2-gacha-record.sunborngame.com").unwrap();
    assert_eq!(chain.len(), 1);
    assert!(matches!(key, PrivateKeyDer::Pkcs8(_)));
    // Legacy migration: another dir reuses the same CA instead of generating a new one.
    let other = root.join("other").join("certs");
    let migrated = ensure_certificate(&other, &[dir.clone()]).unwrap();
    assert_eq!(migrated.cn, authority.cn);
    assert_eq!(migrated.cert_der, authority.cert_der);
    // Mismatched cert/key must be rejected without overwriting.
    let bad = root.join("bad").join("certs");
    ensure_certificate(&bad, &[]).unwrap();
    let a_blocks = ::pem::parse_many(fs::read_to_string(dir.join("mitmproxy-ca.pem")).unwrap()).unwrap();
    let a_key = ::pem::encode(a_blocks.iter().find(|b| b.tag() == "PRIVATE KEY").unwrap());
    let bad_blocks = ::pem::parse_many(fs::read_to_string(bad.join("mitmproxy-ca.pem")).unwrap()).unwrap();
    let bad_cert = ::pem::encode(bad_blocks.iter().find(|b| b.tag() == "CERTIFICATE").unwrap());
    let mismatched = format!("{a_key}{bad_cert}");
    fs::write(bad.join("mitmproxy-ca.pem"), &mismatched).unwrap();
    assert!(ensure_certificate(&bad, &[]).is_err());
    assert_eq!(fs::read_to_string(bad.join("mitmproxy-ca.pem")).unwrap(), mismatched);
    let _ = fs::remove_dir_all(root);
}
