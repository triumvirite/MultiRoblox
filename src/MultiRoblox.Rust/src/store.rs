use crate::Result;
use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    mem::zeroed,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::LocalFree,
    Security::Cryptography::*,
    System::{Com::CoCreateGuid, SystemInformation::GetSystemTime},
};

pub fn string(v: &Value) -> &str {
    v.as_str().unwrap_or("")
}

pub fn guid() -> String {
    unsafe {
        let mut id = zeroed();
        assert_eq!(CoCreateGuid(&mut id), 0);
        format!(
            "{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
            id.data1,
            id.data2,
            id.data3,
            u16::from_be_bytes([id.data4[0], id.data4[1]]),
            u64::from_be_bytes(id.data4) & 0xffffffffffff
        )
    }
}

pub fn now() -> String {
    unsafe {
        let mut t = zeroed();
        GetSystemTime(&mut t);
        format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
            t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond, t.wMilliseconds
        )
    }
}

fn protect(data: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    let blob = |s: &[u8]| CRYPT_INTEGER_BLOB {
        cbData: s.len() as u32,
        pbData: s.as_ptr().cast_mut(),
    };
    let entropy = blob(b"MultiRoblox.v1.accounts");
    let input = blob(data);
    unsafe {
        let mut output = zeroed();
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                &entropy,
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(
                "Windows could not open or protect the account file. The original was left intact."
                    .into(),
            );
        }
        let mut bytes = Vec::new();
        if encrypt {
            bytes.push(1)
        }
        if output.cbData > 0 {
            bytes.extend_from_slice(std::slice::from_raw_parts(
                output.pbData,
                output.cbData as usize,
            ));
        }
        LocalFree(output.pbData.cast());
        Ok(bytes)
    }
}

pub fn write(path: &Path, data: &[u8]) -> Result<()> {
    let temp = path.with_extension(format!("{}.tmp", guid()));
    let result = (|| -> std::io::Result<()> {
        let mut f = fs::File::create_new(&temp)?;
        f.write_all(data)?;
        f.sync_all()?;
        drop(f);
        fs::rename(&temp, path)
    })();
    if let Err(e) = result {
        let _ = fs::remove_file(temp);
        return Err(format!("Could not save {}: {e}", path.display()));
    }
    Ok(())
}

pub fn groups(text: &str) -> Value {
    let mut groups = Vec::<String>::new();
    for category in text.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if !category.eq_ignore_ascii_case("All Accounts")
            && !groups.iter().any(|g| g.eq_ignore_ascii_case(category))
        {
            groups.push(category.into());
        }
    }
    json!(groups)
}

fn decode(blob: &[u8]) -> Result<Vec<Value>> {
    if blob.first() != Some(&1) {
        return Err("Unsupported or passphrase-protected account file. No changes made.".into());
    }
    let mut accounts: Vec<Value> =
        serde_json::from_slice(&protect(&blob[1..], false)?).map_err(|_| "Invalid account data")?;
    let mut ids = std::collections::HashSet::new();
    for a in &mut accounts {
        let id = string(&a["Id"]);
        if id.len() != 36
            || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
            || !ids.insert(id.to_owned())
        {
            return Err("Invalid or duplicate account ID".into());
        }
        if a["Categories"].as_array().is_none_or(Vec::is_empty) {
            let group = string(&a["Group"]).trim();
            a["Categories"] = if group.is_empty() {
                json!([])
            } else {
                json!([group])
            };
            a["Group"] = json!("");
        }
    }
    accounts.sort_by_key(|a| a["Order"].as_i64().unwrap_or(0));

    Ok(accounts)
}

fn metadata(bytes: &[u8]) -> Result<Vec<Value>> {
    let rows: Vec<Value> =
        serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes)).map_err(
            |_| "Choose a plain JSON account list. Encrypted third-party files cannot be imported.",
        )?;
    let mut output = Vec::new();
    for r in rows {
        let user = string(&r["Username"]).trim();
        let uid = r.get("UserID").unwrap_or(&r["UserId"]);
        let uid = uid
            .as_u64()
            .or_else(|| string(uid).parse().ok())
            .filter(|n| *n > 0 && *n <= i64::MAX as u64);
        let Some(uid) = uid else {
            continue;
        };
        if user.is_empty()
            || user.len() > 32
            || !user.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            continue;
        }
        // Only carry display fields. Each account must sign in through Roblox.
        let mut a = account(user, uid, "");
        a["Alias"] = json!(string(&r["Alias"]));
        a["Note"] = json!(string(r.get("Description").unwrap_or(&r["Note"])));
        a["Categories"] = groups(string(&r["Group"]));
        output.push(a);
    }
    Ok(output)
}

pub struct Store {
    pub root: PathBuf,
    pub accounts: Vec<Value>,
    pub settings: Value,
}

impl Store {
    pub fn open(root: PathBuf) -> Result<Self> {
        fs::create_dir_all(&root).map_err(|e| e.to_string())?;
        let path = root.join("accounts.dat");
        let accounts: Vec<Value> = match fs::read(&path) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => vec![],
            Err(e) => return Err(e.to_string()),
            Ok(blob) => decode(&blob)?,
        };
        let settings: Value = match fs::read(root.join("settings.json")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
            Err(e) => return Err(e.to_string()),
            Ok(bytes) => serde_json::from_slice(&bytes)
                .map_err(|_| "Invalid settings file. No changes made.")?,
        };
        if !settings.is_object() {
            return Err("Invalid settings file".into());
        }
        Ok(Self {
            root,
            accounts,
            settings,
        })
    }

    pub fn backup(&self, path: &Path) -> Result<()> {
        if !path
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("dat"))
        {
            return Err("Choose a .dat file.".into());
        }
        if let Ok(existing) = path.canonicalize() {
            if existing.starts_with(self.root.canonicalize().map_err(|e| e.to_string())?) {
                return Err("Save the backup outside the active profile.".into());
            }
        }
        let bytes = serde_json::to_vec(&self.accounts).map_err(|e| e.to_string())?;
        write(path, &protect(&bytes, true)?)
    }

    pub fn additions(&self, path: &Path, plain: bool) -> Result<Vec<Value>> {
        if fs::metadata(path).map_err(|e| e.to_string())?.len() > 32 * 1024 * 1024 {
            return Err("Account file exceeds 32 MiB.".into());
        }
        let bytes = fs::read(path).map_err(|e| e.to_string())?;
        let rows = if plain {
            metadata(&bytes)?
        } else {
            decode(&bytes)?
        };
        let mut ids = std::collections::HashSet::new();
        let mut users = std::collections::HashSet::new();
        for a in &self.accounts {
            ids.insert(string(&a["Id"]).to_lowercase());
            users.insert(a["UserId"].as_u64().unwrap_or(0));
        }
        let mut result = vec![];
        for a in rows {
            let uid = a["UserId"].as_u64().unwrap_or(0);
            let id = string(&a["Id"]).to_lowercase();
            if uid != 0 && !users.contains(&uid) && !ids.contains(&id) {
                users.insert(uid);
                ids.insert(id);
                result.push(a);
            }
        }
        Ok(result)
    }

    pub fn save_accounts(&mut self) -> Result<()> {
        for (i, a) in self.accounts.iter_mut().enumerate() {
            a["Order"] = json!(i);
        }
        let bytes = protect(
            &serde_json::to_vec(&self.accounts).map_err(|e| e.to_string())?,
            true,
        )?;
        let dest = self.root.join("accounts.dat");
        let backup = self.root.join("accounts.before-rust.dat");
        if dest.exists() && !backup.exists() {
            fs::copy(&dest, backup).map_err(|e| e.to_string())?;
        }
        write(&dest, &bytes)
    }

    pub fn save_settings(&self) -> Result<()> {
        write(
            &self.root.join("settings.json"),
            &serde_json::to_vec_pretty(&self.settings).map_err(|e| e.to_string())?,
        )
    }

    pub fn edit_accounts(&mut self, change: impl FnOnce(&mut Vec<Value>)) -> Result<()> {
        let before = self.accounts.clone();
        change(&mut self.accounts);
        if let Err(e) = self.save_accounts() {
            self.accounts = before;
            return Err(e);
        }
        Ok(())
    }

    pub fn game(&mut self, key: &str, place: u64, name: &str, remove: bool) -> Result<()> {
        let mut list = self.settings[key].as_array().cloned().unwrap_or_default();
        list.retain(|g| g["PlaceId"] != place);
        if !remove {
            let mut g = json!({"PlaceId":place,"Name":name});
            if key == "Recents" {
                g["LastPlayed"] = json!(now());
                list.truncate(29)
            }
            list.insert(0, g);
        }
        self.settings[key] = Value::Array(list);
        self.save_settings()
    }
}

pub fn account(name: &str, user: u64, session: &str) -> Value {
    let id = guid();
    let tracker = 100_000_000_000u64 + u64::from_str_radix(&id[..8], 16).unwrap();
    json!({"Id":id,"Username":name,"DisplayName":name,"UserId":user,"SecurityToken":session,
           "Categories":[],"Alias":"","Note":"","BrowserTrackerId":tracker})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires PowerShell 7 with .NET ProtectedData"]
    fn dotnet_interoperability() {
        let root = std::env::temp_dir().join(guid());
        fs::create_dir(&root).unwrap();
        let run = |script: &str| {
            let status = std::process::Command::new("pwsh")
                .args(["-NoProfile", "-NonInteractive", "-Command", script])
                .current_dir(&root)
                .status()
                .unwrap();
            assert!(status.success());
        };
        run(r#"
            $ErrorActionPreference='Stop'
            $entropy=[Text.Encoding]::UTF8.GetBytes('MultiRoblox.v1.accounts')
            $json=ConvertTo-Json -InputObject @(@{Id=[guid]::NewGuid();Username='Fixture';Group='Mains';UserId=1;SecurityToken='test-only'})
            $cipher=[Security.Cryptography.ProtectedData]::Protect([Text.Encoding]::UTF8.GetBytes($json),$entropy,'CurrentUser')
            [IO.File]::WriteAllBytes('accounts.dat', [byte[]](@(1)+$cipher))
        "#);
        let mut store = Store::open(root.clone()).unwrap();
        assert_eq!(store.accounts[0]["Categories"], json!(["Mains"]));
        store
            .edit_accounts(|list| list[0]["Alias"] = json!("Edited"))
            .unwrap();
        run(r#"
            $ErrorActionPreference='Stop'
            $data=[IO.File]::ReadAllBytes('accounts.dat')
            $entropy=[Text.Encoding]::UTF8.GetBytes('MultiRoblox.v1.accounts')
            $plain=[Security.Cryptography.ProtectedData]::Unprotect($data[1..($data.Length-1)],$entropy,'CurrentUser')
            $user=ConvertFrom-Json -InputObject ([Text.Encoding]::UTF8.GetString($plain))
            if($data[0] -ne 1 -or $user.Alias -ne 'Edited' -or $user.SecurityToken -ne 'test-only'){throw 'Round trip failed'}
        "#);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn encrypted_backup_and_metadata_merge() {
        let dir = std::env::temp_dir().join(guid());
        let mut data = Store::open(dir.join("profile")).unwrap();
        data.accounts.push(account("A", 1, "test-only"));
        let path = dir.join("backup.dat");
        data.backup(&path).unwrap();
        assert!(data.additions(&path, false).unwrap().is_empty());
        data.accounts.clear();
        assert_eq!(data.additions(&path, false).unwrap()[0]["Username"], "A");
        fs::write(&path,br#"[{"Username":"A","UserID":"1","Group":"Team","SecurityToken":"ignored"},{"Username":"A","UserId":1}]"#).unwrap();
        let rows = data.additions(&path, true).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["SecurityToken"], "");
        assert_eq!(rows[0]["Categories"], json!(["Team"]));
        assert!(data.additions(&path, false).is_err());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn disk_round_trip_and_corruption_guard() {
        let root = std::env::temp_dir().join(guid());
        let mut s = Store::open(root.clone()).unwrap();
        s.accounts.push(account("Alice", 1, "synthetic-test-token"));
        s.settings["FutureField"] = json!(42);
        s.save_accounts().unwrap();
        s.game("Recents", 123, "Example", false).unwrap();
        s.game("Recents", 123, "Example", false).unwrap();
        let path = root.join("accounts.dat");
        let saved = fs::read(&path).unwrap();
        assert_eq!(saved[0], 1);
        assert!(!String::from_utf8_lossy(&saved).contains("synthetic-test-token"));
        let mut s = Store::open(root.clone()).unwrap();
        assert_eq!(s.accounts[0]["Username"], "Alice");
        assert_eq!(s.settings["FutureField"], 42);
        assert_eq!(s.settings["Recents"].as_array().unwrap().len(), 1);
        s.edit_accounts(|list| list.clear()).unwrap();
        assert!(Store::open(root.clone()).unwrap().accounts.is_empty());
        assert_eq!(
            fs::read(root.join("accounts.before-rust.dat")).unwrap(),
            saved
        );
        fs::write(&path, [2, 3, 4]).unwrap();
        assert!(Store::open(root.clone()).is_err());
        assert_eq!(fs::read(&path).unwrap(), [2, 3, 4]);
        fs::remove_dir_all(root).unwrap();
    }
}
