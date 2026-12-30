use crate::{
    api::{check, Handle},
    store, wide, Result,
};
use serde_json::Value;
use std::{
    env, fs,
    path::Path,
    process::Command,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{Networking::WinHttp::*, Security::Cryptography::*};

pub const VERSION: &str = match option_env!("MULTIROBLOX_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
const ASSET: &str = "MultiRoblox-Rust.exe";
const LIMIT: usize = 16 * 1024 * 1024;

pub struct Release {
    pub tag: String,
    digest: String,
    size: usize,
}

// This connection is deliberately isolated from the authenticated Roblox client.
fn get(host: &str, path: &str, limit: usize) -> Result<Vec<u8>> {
    unsafe {
        let http = Handle::new(WinHttpOpen(
            wide("MultiRoblox-Rust").as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        check(WinHttpSetTimeouts(http.0, 5000, 8000, 10000, 20000))?;
        let conn = Handle::new(WinHttpConnect(http.0, wide(host).as_ptr(), 443, 0))?;
        let req = Handle::new(WinHttpOpenRequest(
            conn.0,
            wide("GET").as_ptr(),
            wide(path).as_ptr(),
            null(),
            null(),
            null(),
            WINHTTP_FLAG_SECURE,
        ))?;
        let policy = WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP;
        check(WinHttpSetOption(
            req.0,
            WINHTTP_OPTION_REDIRECT_POLICY,
            (&policy as *const u32).cast(),
            4,
        ))?;
        check(WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0))?;
        check(WinHttpReceiveResponse(req.0, null_mut()))?;
        let mut code = 0u32;
        check(WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&mut code as *mut u32).cast(),
            &mut 4,
            null_mut(),
        ))?;
        if code != 200 {
            return Err(format!("GitHub returned HTTP {code}"));
        }
        req.read(limit)
    }
}

fn version(s: &str) -> Result<[u32; 3]> {
    let mut parts = s.split('.');
    let mut numbers = [0; 3];
    for n in &mut numbers {
        *n = parts
            .next()
            .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse().ok())
            .ok_or("Invalid version")?;
    }
    if parts.next().is_some() {
        return Err("Invalid version".into());
    }
    Ok(numbers)
}

fn parse(meta: &Value) -> Result<Option<Release>> {
    let tag = store::string(&meta["tag_name"]);
    if version(tag.strip_prefix('v').ok_or("Invalid release tag")?)? <= version(VERSION)? {
        return Ok(None);
    }
    let file = meta["assets"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|f| f["name"] == ASSET)
        .ok_or("Latest release has no native Rust executable yet.")?;
    let digest = store::string(&file["digest"])
        .strip_prefix("sha256:")
        .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("Missing release checksum.")?;
    let size = file["size"]
        .as_u64()
        .filter(|s| *s > 0 && *s <= LIMIT as u64)
        .ok_or("Invalid release size.")?;
    Ok(Some(Release {
        tag: tag.into(),
        digest: digest.into(),
        size: size as usize,
    }))
}

pub fn latest() -> Result<Option<Release>> {
    let bytes = get(
        "api.github.com",
        "/repos/triumvirite/MultiRoblox/releases/latest",
        1024 * 1024,
    )?;
    parse(&serde_json::from_slice(&bytes).map_err(|_| "Invalid GitHub release response.")?)
}

fn digest(bytes: &[u8]) -> Result<String> {
    let mut hash = [0u8; 32];
    if unsafe {
        BCryptHash(
            BCRYPT_SHA256_ALG_HANDLE,
            null(),
            0,
            bytes.as_ptr(),
            bytes.len() as u32,
            hash.as_mut_ptr(),
            32,
        )
    } != 0
    {
        return Err("Could not verify download.".into());
    }
    Ok(hash.iter().map(|b| format!("{b:02x}")).collect())
}

impl Release {
    pub fn download(&self) -> Result<Vec<u8>> {
        let bytes = get(
            "github.com",
            &format!(
                "/triumvirite/MultiRoblox/releases/download/{}/{ASSET}",
                self.tag
            ),
            self.size,
        )?;
        if bytes.len() != self.size || !bytes.starts_with(b"MZ") || digest(&bytes)? != self.digest {
            return Err(
                "Update verification failed. Your current installation is unchanged.".into(),
            );
        }
        Ok(bytes)
    }
}

// Windows permits renaming the running image. Keep its previous version for rollback.
fn swap(path: &Path, bytes: &[u8], start: impl FnOnce() -> std::io::Result<()>) -> Result<()> {
    let old = path.with_extension("previous.exe");
    let new = path.with_extension(format!("{}.new", store::guid()));
    store::write(&new, bytes)?;
    if let Err(e) = fs::rename(path, &old) {
        let _ = fs::remove_file(new);
        return Err(format!("Could not move the current executable. {e}"));
    }
    if let Err(e) = fs::rename(&new, path).and_then(|_| start()) {
        fs::rename(&old, path)
            .map_err(|err| format!("Restart failed. Restore {} manually. {err}", old.display()))?;
        let _ = fs::remove_file(new);
        return Err(format!("Update rolled back. {e}"));
    }
    Ok(())
}

pub fn install(bytes: &[u8]) -> Result<()> {
    let path = env::current_exe().map_err(|e| e.to_string())?;
    swap(&path, bytes, || Command::new(&path).spawn().map(|_| ()))
}

#[test]
fn rust_release_only_and_rollback() {
    use serde_json::json;
    assert!(version("3.0.1/other").is_err());
    assert!(version("2.10.0").unwrap() > version("2.9.10").unwrap());
    let mut meta = json!({"tag_name":"v999.0.0","assets":[{"name":"MultiRoblox.exe","size":3}]});
    assert!(parse(&meta).is_err());
    meta["assets"][0]["name"] = json!(ASSET);
    assert!(parse(&meta).is_err());
    let sha = digest(b"abc").unwrap();
    assert_eq!(
        sha,
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    meta["assets"][0]["digest"] = json!(format!("sha256:{sha}"));
    assert!(parse(&meta).unwrap().is_some());
    let dir = env::temp_dir().join(store::guid());
    fs::create_dir(&dir).unwrap();
    let file = dir.join("fixture.exe");
    fs::write(&file, b"original").unwrap();
    assert!(swap(&file, b"new", || Err(std::io::Error::other("failed"))).is_err());
    assert_eq!(fs::read(&file).unwrap(), b"original");
    swap(&file, b"new", || Ok(())).unwrap();
    assert_eq!(fs::read(&file).unwrap(), b"new");
    assert_eq!(
        fs::read(file.with_extension("previous.exe")).unwrap(),
        b"original"
    );
    fs::remove_dir_all(dir).unwrap();
}
