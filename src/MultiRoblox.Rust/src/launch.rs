use crate::{
    store::{string, write},
    Result,
};
use serde_json::{json, Value};
use std::{
    env, fs,
    mem::{size_of, zeroed},
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
    process::{Child, Command},
    ptr::{null, null_mut},
    time::{Instant, SystemTime, UNIX_EPOCH},
};
use windows_sys::core::w;
use windows_sys::Win32::{
    Foundation::*,
    System::{JobObjects::*, Threading::CreateEventW},
    UI::WindowsAndMessaging::*,
};

#[derive(Clone, Default, Debug)]
pub struct Join {
    pub place: u64,
    pub job: String,
    pub link: String,
    pub access: String,
    pub follow: u64,
}

pub fn encode(text: &str) -> String {
    use std::fmt::Write;
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
            out.push(b as char)
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

pub fn decode(text: &str) -> Result<String> {
    let mut bytes = vec![];
    let mut it = text.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let mut digit = || {
                it.next()
                    .and_then(|c| (c as char).to_digit(16))
                    .ok_or("Invalid URL escape")
            };
            bytes.push((digit()? * 16 + digit()?) as u8);
        } else {
            bytes.push(b)
        }
    }
    String::from_utf8(bytes).map_err(|_| "Invalid URL encoding".into())
}

impl Join {
    pub fn parse(input: &str, job: &str) -> Result<Self> {
        let input = input.trim().split('#').next().unwrap_or("");
        let mut join = Self::default();
        if let Ok(place) = input.parse() {
            join.place = place
        } else {
            let (head, mut query) = input.split_once('?').unwrap_or((input, ""));
            let head = head.to_ascii_lowercase();
            if let Some(body) = head
                .strip_prefix("roblox://")
                .or_else(|| head.strip_prefix("roblox-player://"))
            {
                if query.is_empty() {
                    query = input.get(input.len() - body.len()..).unwrap_or("")
                }
            } else {
                let url = head
                    .strip_prefix("https://")
                    .or_else(|| head.strip_prefix("http://"))
                    .unwrap_or(&head);
                let (host, path) = url.split_once('/').unwrap_or((url, ""));
                if host != "roblox.com" && !host.ends_with(".roblox.com") {
                    return Err("Use a Roblox link or a place ID.".into());
                }
                if let Some(id) = path
                    .strip_prefix("games/")
                    .and_then(|s| s.split('/').next())
                {
                    join.place = id.parse().unwrap_or_default()
                }
            }
            for (k, v) in query.split('&').filter_map(|s| s.split_once('=')) {
                let v = decode(v)?;
                match k.to_ascii_lowercase().as_str() {
                    "placeid" => join.place = v.parse().unwrap_or_default(),
                    "gameid" | "jobid" => join.job = v,
                    "linkcode" | "privateserverlinkcode" => join.link = v,
                    "accesscode" => join.access = v,
                    _ => (),
                }
            }
        }
        if !job.trim().is_empty() {
            join.job = job.trim().to_owned()
        }
        if join.place == 0 || join.place > i64::MAX as u64 {
            return Err("Enter a positive place ID or a game link.".into());
        }
        Ok(join)
    }

    fn url(&self) -> String {
        let mut url = "https://assetgame.roblox.com/game/PlaceLauncher.ashx?request=".to_owned();
        let place = self.place;
        if self.follow > 0 {
            url += &format!("RequestFollowUser&userId={}", self.follow)
        } else if !self.access.is_empty() || !self.link.is_empty() {
            url += &format!("RequestPrivateGame&placeId={place}");
            if !self.access.is_empty() {
                url += &format!("&accessCode={}", encode(&self.access))
            }
            if !self.link.is_empty() {
                url += &format!("&linkCode={}", encode(&self.link))
            }
        } else if !self.job.is_empty() {
            url += &format!(
                "RequestGameJob&placeId={place}&gameId={}",
                encode(&self.job)
            )
        } else {
            url += &format!("RequestGame&placeId={place}&isPlayTogetherGame=false")
        }
        url
    }
}

pub fn player(settings: &Value) -> Result<PathBuf> {
    let custom = PathBuf::from(string(&settings["RobloxPlayerPathOverride"]));
    if custom.is_absolute()
        && custom.is_file()
        && custom
            .file_name()
            .is_some_and(|f| f.eq_ignore_ascii_case("RobloxPlayerBeta.exe"))
    {
        return Ok(custom);
    }
    let local = PathBuf::from(env::var_os("LOCALAPPDATA").ok_or("Missing LOCALAPPDATA")?);
    for name in ["Roblox", "Bloxstrap", "Fishstrap"] {
        let Ok(dirs) = fs::read_dir(local.join(name).join("Versions")) else {
            continue;
        };
        if let Some(path) = dirs
            .flatten()
            .map(|d| d.path().join("RobloxPlayerBeta.exe"))
            .filter(|p| p.is_file())
            .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok())
        {
            return Ok(path);
        }
    }
    Err("Roblox Player was not found. Set its path in Settings.".into())
}

fn apply_fps(exe: &std::path::Path, settings: &Value) -> Result<()> {
    let dir = exe
        .parent()
        .ok_or("Invalid player path")?
        .join("ClientSettings");
    let file = dir.join("ClientAppSettings.json");
    let mut config: Value = match fs::read(&file) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|_| "Could not parse Roblox client settings. File unchanged.")?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(e) => return Err(e.to_string()),
    };
    let fields = config.as_object_mut().ok_or("Invalid client settings")?;
    let key = "DFIntTaskSchedulerTargetFps";
    if settings["FpsUnlockerEnabled"] == true {
        let fps = settings["FpsUnlockerTarget"].as_u64().unwrap_or(240);
        let value = json!(if fps == 0 { 10000 } else { fps });
        if fields.get(key) == Some(&value) {
            return Ok(());
        }
        fields.insert(key.into(), value);
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    } else if fields.remove(key).is_none() {
        return Ok(());
    }
    write(&file, &serde_json::to_vec_pretty(&config).unwrap())
}

pub fn multi(enabled: bool) -> Vec<OwnedHandle> {
    if !enabled {
        return vec![];
    }
    [w!("ROBLOX_singletonEvent"), w!("ROBLOX_singletonMutex")]
        .into_iter()
        .filter_map(|name| unsafe {
            let h = CreateEventW(null(), 1, 0, name);
            (!h.is_null()).then(|| OwnedHandle::from_raw_handle(h))
        })
        .collect()
}

pub struct Client {
    job: OwnedHandle,
    pub pid: u32,
    window: HWND,
    slot: i32,
    seen: bool,
    missing: Option<Instant>,
}

struct Search {
    pids: Vec<u32>,
    found: HWND,
}
unsafe extern "system" fn find_window(hwnd: HWND, data: LPARAM) -> BOOL {
    let search = &mut *(data as *mut Search);
    let mut pid = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if search.pids.contains(&pid)
        && IsWindowVisible(hwnd) != 0
        && GetWindow(hwnd, GW_OWNER).is_null()
    {
        search.found = hwnd;
        return 0;
    }
    1
}

impl Client {
    pub fn launch(
        settings: &Value,
        request: Join,
        ticket: &str,
        tracker: u64,
        slot: i32,
    ) -> Result<Self> {
        let exe = player(settings)?;
        apply_fps(&exe, settings)?;
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "Check the system clock")?
            .as_millis();
        let url = encode(&request.url());
        let argument=format!("roblox-player:1+launchmode:play+gameinfo:{ticket}+launchtime:{ts}+placelauncherurl:{url}+browsertrackerid:{tracker}+robloxLocale:en_us+gameLocale:en_us+channel:");
        let child = Command::new(&exe)
            .current_dir(exe.parent().unwrap())
            .arg(argument)
            .spawn()
            .map_err(|e| e.to_string())?;
        Self::track(child, slot)
    }

    fn track(mut child: Child, slot: i32) -> Result<Self> {
        // Own only the process tree we just spawned. Closing the last handle stops the job.
        unsafe {
            let h = CreateJobObjectW(null(), null());
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if h.is_null()
                || SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                ) == 0
                || AssignProcessToJobObject(h, child.as_raw_handle()) == 0
            {
                let error = std::io::Error::last_os_error();
                if !h.is_null() {
                    CloseHandle(h);
                }
                let _ = child.kill();
                return Err(format!("Could not track the launched client: {error}"));
            }
            Ok(Self {
                job: OwnedHandle::from_raw_handle(h),
                pid: child.id(),
                slot,
                window: null_mut(),
                seen: false,
                missing: None,
            })
        }
    }

    pub fn status(&self) -> &str {
        if self.seen {
            "Running"
        } else {
            "Launching"
        }
    }
    pub fn unexpected_exit(&self) -> bool {
        self.seen && self.missing.is_none()
    }

    pub fn alive(&mut self) -> bool {
        unsafe {
            let mut ids = [0usize; 129];
            if QueryInformationJobObject(
                self.job.as_raw_handle(),
                JobObjectBasicProcessIdList,
                ids.as_mut_ptr().cast(),
                size_of_val(&ids) as u32,
                null_mut(),
            ) == 0
            {
                return true;
            }
            let count = ids[0] >> 32;
            if count == 0 {
                return false;
            }
            let pids = &ids[1..=count.min(128)];
            let mut pid = 0;
            if !self.window.is_null() && IsWindowVisible(self.window) != 0 {
                GetWindowThreadProcessId(self.window, &mut pid);
                if pids.contains(&(pid as usize)) {
                    self.missing = None;
                    return true;
                }
            }
            let mut search = Search {
                pids: pids.iter().map(|&p| p as u32).collect(),
                found: null_mut(),
            };
            EnumWindows(Some(find_window), (&mut search as *mut Search) as isize);
            self.window = search.found;
            if !self.window.is_null() {
                if !self.seen && self.slot > 0 {
                    let offset = 38 * (self.slot % 6);
                    SetWindowPos(
                        self.window,
                        null_mut(),
                        offset,
                        offset,
                        0,
                        0,
                        SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOSIZE,
                    );
                }
                self.seen = true;
                self.missing = None;
            } else if self.seen
                && self
                    .missing
                    .get_or_insert_with(Instant::now)
                    .elapsed()
                    .as_secs()
                    >= 3
            {
                return false;
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn child_fixture() {
        if env::var_os("MR_TEST_CHILD").is_some() {
            std::thread::sleep(std::time::Duration::from_secs(30));
        }
    }
    #[test]
    fn ten_isolated_jobs() {
        use windows_sys::Win32::System::Threading::*;
        let mut jobs = vec![];
        let mut handles = vec![];
        for _ in 0..10 {
            let child = Command::new(env::current_exe().unwrap())
                .args(["--exact", "launch::tests::child_fixture"])
                .env("MR_TEST_CHILD", "1")
                .stdout(std::process::Stdio::null())
                .spawn()
                .unwrap();
            unsafe {
                let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, child.id());
                assert!(!h.is_null());
                handles.push(OwnedHandle::from_raw_handle(h));
            }
            jobs.push(Client::track(child, 0).unwrap());
        }
        assert!(jobs.iter_mut().all(Client::alive));
        jobs.remove(0);
        unsafe {
            assert_eq!(
                WaitForSingleObject(handles[0].as_raw_handle(), 3000),
                WAIT_OBJECT_0
            );
        }
        assert!(jobs.iter_mut().all(Client::alive));
        drop(jobs);
        for h in handles {
            unsafe {
                assert_eq!(WaitForSingleObject(h.as_raw_handle(), 3000), WAIT_OBJECT_0);
            }
        }
    }
    #[test]
    fn links() {
        assert!(Join::parse("https://roblox.com.fake/games/123", "").is_err());
        assert!(Join::parse("0", "").is_err());
        assert!(Join::parse("123", "")
            .unwrap()
            .url()
            .contains("RequestGame&placeId=123&isPlayTogetherGame=false"));
        assert!(Join::parse("roblox://placeId=123&gameId=abc", "")
            .unwrap()
            .url()
            .ends_with("placeId=123&gameId=abc"));
        assert!(Join::parse(
            "https://www.roblox.com/games/123/name?privateServerLinkCode=a%2Bb",
            ""
        )
        .unwrap()
        .url()
        .ends_with("placeId=123&linkCode=a%2Bb"));
    }
    #[test]
    fn fps_preserves_other_settings() {
        let root = env::temp_dir().join(crate::store::guid());
        let path = root.join("ClientSettings/ClientAppSettings.json");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, br#"{"existing":true}"#).unwrap();
        let exe = root.join("player.exe");
        apply_fps(
            &exe,
            &json!({"FpsUnlockerEnabled":true,"FpsUnlockerTarget":120}),
        )
        .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap()
                ["DFIntTaskSchedulerTargetFps"],
            120
        );
        apply_fps(&exe, &json!({})).unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&fs::read(&path).unwrap()).unwrap(),
            json!({"existing":true})
        );
        fs::remove_dir_all(root).unwrap();
    }
}
