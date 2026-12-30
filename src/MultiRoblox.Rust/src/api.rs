use crate::{
    launch::{encode, Join},
    store::string,
    wide, Result,
};
use serde_json::{json, Value};
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
};
use windows_sys::Win32::Networking::WinHttp::*;

pub(crate) struct Handle(pub(crate) *mut c_void);
impl Handle {
    pub(crate) fn new(raw: *mut c_void) -> Result<Self> {
        if raw.is_null() {
            Err(std::io::Error::last_os_error().to_string())
        } else {
            Ok(Self(raw))
        }
    }
    pub(crate) fn read(&self, limit: usize) -> Result<Vec<u8>> {
        let mut data = vec![];
        let mut buf = [0u8; 16384];
        loop {
            let mut read = 0;
            unsafe {
                check(WinHttpReadData(
                    self.0,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut read,
                ))?;
            }
            if read == 0 {
                return Ok(data);
            }
            if data.len() + read as usize > limit {
                return Err("Response too large".into());
            }
            data.extend_from_slice(&buf[..read as usize]);
        }
    }
    fn header(&self, name: &str, index: &mut u32) -> Option<String> {
        let mut text = [0u16; 8192];
        let mut len = size_of_val(&text) as u32;
        let ok = unsafe {
            WinHttpQueryHeaders(
                self.0,
                WINHTTP_QUERY_CUSTOM,
                wide(name).as_ptr(),
                text.as_mut_ptr().cast(),
                &mut len,
                index,
            )
        };
        (ok != 0).then(|| String::from_utf16_lossy(&text[..len as usize / 2]))
    }
}
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            WinHttpCloseHandle(self.0);
        }
    }
}

pub struct Api {
    pub session: String,
    csrf: String,
    http: Handle,
}
pub enum Action {
    Login,
    Check,
    Launch(Join),
    Servers(u64),
    Find(String),
    Profile,
    Utility(&'static str, String),
    Name(u64),
}
pub enum Output {
    User(Value),
    Launch(Join, String),
    Servers(Vec<(String, Join)>),
    Players(Vec<(String, Join)>),
    Info(String),
    Name(u64, String),
}

pub(crate) fn check(ok: i32) -> Result<()> {
    if ok == 0 {
        Err(std::io::Error::last_os_error().to_string())
    } else {
        Ok(())
    }
}

impl Api {
    pub fn new(session: String) -> Result<Self> {
        if session.is_empty() || session.bytes().any(|b| b <= 32 || b >= 127 || b == b';') {
            return Err("Invalid session. Please sign in again.".into());
        }
        unsafe {
            let http = Handle::new(WinHttpOpen(
                wide("MultiRoblox/2.1").as_ptr(),
                WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                null(),
                null(),
                0,
            ))?;
            check(WinHttpSetTimeouts(http.0, 5000, 8000, 10000, 15000))?;
            Ok(Self {
                session,
                http,
                csrf: String::new(),
            })
        }
    }

    // Only application-defined Roblox endpoints receive a session. Never follow redirects.
    fn request(
        &mut self,
        host: &'static str,
        method: &str,
        path: &str,
        body: &str,
    ) -> Result<(Option<String>, Vec<u8>)> {
        if !host.ends_with(".roblox.com") || !path.starts_with('/') {
            return Err("Invalid service endpoint".into());
        }
        unsafe {
            let conn = Handle::new(WinHttpConnect(self.http.0, wide(host).as_ptr(), 443, 0))?;
            for attempt in 0..2 {
                let req = Handle::new(WinHttpOpenRequest(
                    conn.0,
                    wide(method).as_ptr(),
                    wide(path).as_ptr(),
                    null(),
                    null(),
                    null(),
                    WINHTTP_FLAG_SECURE,
                ))?;
                let disabled = WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_REDIRECTS;
                check(WinHttpSetOption(
                    req.0,
                    WINHTTP_OPTION_DISABLE_FEATURE,
                    (&disabled as *const u32).cast(),
                    4,
                ))?;
                let mut headers=format!("Cookie: .ROBLOSECURITY={}\r\nOrigin: https://www.roblox.com\r\nReferer: https://www.roblox.com/\r\nContent-Type: application/json\r\n",self.session);
                if !self.csrf.is_empty() {
                    headers += &format!("X-CSRF-TOKEN: {}\r\n", self.csrf)
                }
                let size = body.len() as u32;
                check(WinHttpSendRequest(
                    req.0,
                    wide(&headers).as_ptr(),
                    u32::MAX,
                    if size == 0 {
                        null()
                    } else {
                        body.as_ptr().cast()
                    },
                    size,
                    size,
                    0,
                ))?;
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
                if code == 401 {
                    return Err("Session expired. Please sign in again.".into());
                }
                if req.header("rblx-challenge-id", &mut 0).is_some() {
                    return Err(
                        "Roblox needs verification. Open the account in the browser.".into(),
                    );
                }
                if code == 403 && attempt == 0 && method != "GET" {
                    if let Some(token) = req.header("x-csrf-token", &mut 0) {
                        self.csrf = token;
                        continue;
                    }
                }
                if !(200..300).contains(&code) {
                    return Err(format!("Roblox returned HTTP {code}"));
                }
                let mut index = 0;
                while let Some(raw) = req.header("set-cookie", &mut index) {
                    if let Some(value) = raw
                        .split(';')
                        .next()
                        .and_then(|p| p.strip_prefix(".ROBLOSECURITY="))
                    {
                        if !value.is_empty()
                            && !value.starts_with("delete")
                            && value.bytes().all(|b| b > 32 && b < 127)
                        {
                            self.session = value.to_owned()
                        }
                    }
                }
                let data = req.read(8_000_000)?;
                return Ok((req.header("rbx-authentication-ticket", &mut 0), data));
            }
        }
        Err("Roblox declined the request".into())
    }
    fn get(&mut self, host: &'static str, path: &str) -> Result<Value> {
        let (_, bytes) = self.request(host, "GET", path, "")?;
        serde_json::from_slice(&bytes).map_err(|_| "Unexpected response from Roblox".into())
    }
    fn post(&mut self, host: &'static str, path: &str, body: Value) -> Result<Value> {
        let (_, bytes) = self.request(host, "POST", path, &body.to_string())?;
        if bytes.is_empty() {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&bytes).map_err(|_| "Unexpected response from Roblox".into())
    }
    fn user(&mut self) -> Result<Value> {
        let v = self.get("users.roblox.com", "/v1/users/authenticated")?;
        if v["id"].as_u64().unwrap_or(0) == 0 || string(&v["name"]).is_empty() {
            return Err("Unexpected account response".into());
        }
        Ok(v)
    }
    pub fn run(&mut self, action: Action) -> Result<Output> {
        match action {
            Action::Check | Action::Login => Ok(Output::User(self.user()?)),
            Action::Launch(join) => {
                let (ticket, _) =
                    self.request("auth.roblox.com", "POST", "/v1/authentication-ticket", "")?;
                let ticket = ticket
                    .filter(|t| !t.is_empty())
                    .ok_or("No launch ticket returned")?;
                Ok(Output::Launch(join, ticket))
            }
            Action::Name(place) => {
                let info = self.get(
                    "games.roblox.com",
                    &format!("/v1/games/multiget-place-details?placeIds={place}"),
                )?;
                let name = info[0]["name"].as_str().ok_or("Place name unavailable")?;
                Ok(Output::Name(place, name.to_owned()))
            }
            Action::Servers(place) => {
                let mut results = vec![];
                let mut cursor = String::new();
                for _ in 0..10 {
                    let page = self.get(
                        "games.roblox.com",
                        &format!(
                            "/v1/games/{place}/servers/Public?sortOrder=Asc&limit=100&cursor={}",
                            encode(&cursor)
                        ),
                    )?;
                    for s in page["data"].as_array().ok_or("Server list unavailable")? {
                        let players = s["playing"].as_u64().unwrap_or(0);
                        let max = s["maxPlayers"].as_u64().unwrap_or(0);
                        let job = string(&s["id"]);
                        if players >= max || job.is_empty() {
                            continue;
                        }
                        let label = format!(
                            "{players}/{max} players    {} ms    {} FPS    {job}",
                            s["ping"],
                            s["fps"].as_f64().unwrap_or(0.0).round()
                        );
                        results.push((
                            players,
                            label,
                            Join {
                                place,
                                job: job.to_owned(),
                                ..Join::default()
                            },
                        ));
                    }
                    cursor = string(&page["nextPageCursor"]).to_owned();
                    if cursor.is_empty() {
                        break;
                    }
                }
                results.sort_by_key(|row| row.0);
                Ok(Output::Servers(
                    results
                        .into_iter()
                        .map(|(_, label, j)| (label, j))
                        .collect(),
                ))
            }
            Action::Find(query) => {
                let mut names = vec![];
                let mut ids = vec![];
                for name in query
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|s| !s.is_empty())
                    .take(50)
                {
                    if let Ok(id) = name.parse::<u64>() {
                        ids.push(id)
                    } else {
                        names.push(name)
                    }
                }
                if !names.is_empty() {
                    let info = self.post(
                        "users.roblox.com",
                        "/v1/usernames/users",
                        json!({"usernames":names,"excludeBannedUsers":false}),
                    )?;
                    for user in info["data"].as_array().into_iter().flatten() {
                        if let Some(id) = user["id"].as_u64() {
                            ids.push(id)
                        }
                    }
                }
                if ids.is_empty() {
                    return Err("No matching players.".into());
                }
                let info = self.post(
                    "presence.roblox.com",
                    "/v1/presence/users",
                    json!({"userIds":ids}),
                )?;
                let mut rows = vec![];
                for p in info["userPresences"].as_array().into_iter().flatten() {
                    let id = p["userId"].as_u64().unwrap_or(0);
                    let place = p["placeId"].as_u64().unwrap_or(0);
                    let state = match p["userPresenceType"].as_u64() {
                        Some(1) => "Online",
                        Some(2) => "In game",
                        Some(3) => "In Studio",
                        _ => "Offline",
                    };
                    let label = format!("{id}     {state}     {}", string(&p["lastLocation"]));
                    let job = string(&p["gameId"]).to_owned();
                    rows.push((
                        label,
                        Join {
                            place,
                            follow: if job.is_empty() { id } else { 0 },
                            job,
                            ..Join::default()
                        },
                    ));
                }
                Ok(Output::Players(rows))
            }
            Action::Profile => {
                let u = self.user()?;
                let balance = self
                    .get("economy.roblox.com", "/v1/user/currency")
                    .unwrap_or_default();
                let premium = self
                    .get(
                        "premiumfeatures.roblox.com",
                        &format!("/v1/users/{}/validate-membership", u["id"]),
                    )
                    .unwrap_or_default();
                let desc = self
                    .get("users.roblox.com", "/v1/description")
                    .unwrap_or_default();
                let email = self
                    .get("accountsettings.roblox.com", "/v1/email")
                    .unwrap_or_default();
                let birth = self
                    .get("users.roblox.com", "/v1/birthdate")
                    .unwrap_or_default();
                Ok(Output::Info(format!("{} (@{})\nUser ID {}\nRobux  {}\nPremium  {}\nEmail verified  {}\nBirthday  {}-{}-{}\n\n{}",string(&u["displayName"]),string(&u["name"]),u["id"],balance["robux"],premium,email["verified"],birth["birthYear"],birth["birthMonth"],birth["birthDay"],string(&desc["description"]))))
            }
            Action::Utility(kind, value) => {
                let id = value.trim().parse::<u64>().ok().filter(|n| *n > 0);
                let number = || id.ok_or("Enter a numeric ID");
                match kind {
                    "description" => {
                        self.post(
                            "users.roblox.com",
                            "/v1/description",
                            json!({"description":value}),
                        )?;
                    }
                    "block" | "unblock" => {
                        self.post(
                            "accountsettings.roblox.com",
                            &format!("/v1/users/{}/{kind}", number()?),
                            json!({}),
                        )?;
                    }
                    "join" => {
                        self.post(
                            "groups.roblox.com",
                            &format!("/v1/groups/{}/users", number()?),
                            json!({}),
                        )?;
                    }
                    "leave" => {
                        let user = self.user()?;
                        self.request(
                            "groups.roblox.com",
                            "DELETE",
                            &format!("/v1/groups/{}/users/{}", number()?, user["id"]),
                            "",
                        )?;
                    }
                    "logout" => {
                        self.post("auth.roblox.com", "/v2/logout-other-sessions", json!({}))?;
                    }
                    _ => return Err("Unknown account action".into()),
                }
                Ok(Output::Info("Roblox accepted the change.".into()))
            }
        }
    }
}
