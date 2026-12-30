use crate::{
    api::{Action, Api, Output},
    browser,
    launch::{self, Client, Join},
    store::{self, string, Store},
    theme,
    ui::*,
    update, wide, Result,
};
use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    env, fs,
    mem::zeroed,
    os::windows::io::{FromRawHandle, OwnedHandle},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc::{self, Receiver, Sender},
    thread,
    time::{Duration, Instant},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{Performance::QueryPerformanceCounter, Threading::CreateMutexW},
        UI::{Shell::ShellExecuteW, WindowsAndMessaging::*},
    },
};

struct Session {
    id: String,
    game: String,
    client: Option<Client>,
    join: Join,
}
struct Reply {
    id: String,
    login: bool,
    quiet: bool,
    session: String,
    value: Result<Output>,
}
enum Event {
    Release(Result<Option<update::Release>>),
    Download(Result<Vec<u8>>),
    Call(crate::control::Call, Instant),
    Reply(Reply),
    Browser(String, Result<Option<String>>),
}

struct App {
    host: Option<crate::control::Host>,
    w: Window,
    data: Store,
    demo: bool,
    visible: Vec<usize>,
    teams: Vec<String>,
    games: Vec<(String, Join)>,
    sessions: Vec<Session>,
    health: HashMap<String, bool>,
    pending: VecDeque<(String, Action, bool)>,
    busy: HashSet<String>,
    launching: HashSet<String>,
    next_refresh: Option<Instant>,
    next_launch: Instant,
    multi: Vec<OwnedHandle>,
    sender: Sender<Event>,
    receiver: Receiver<Event>,
    tray: bool,
    timer: u32,
    signing_in: bool,
    checking: bool,
    restart: Option<Vec<u8>>,
}

fn id(a: &Value) -> &str {
    string(&a["Id"])
}
fn name(a: &Value) -> &str {
    string(&a["Username"])
}
fn categories(a: &Value) -> impl Iterator<Item = &str> {
    a["Categories"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
}
fn flag(value: &Value, default: bool) -> bool {
    value.as_bool().unwrap_or(default)
}
fn number(value: &Value) -> u64 {
    value.as_u64().unwrap_or(0)
}
fn shell(location: &str) -> Result<()> {
    let result = unsafe {
        ShellExecuteW(
            null_mut(),
            w!("open"),
            wide(location).as_ptr(),
            null(),
            null(),
            SW_SHOW,
        )
    };
    if result as usize <= 32 {
        return Err("Windows could not open that location.".into());
    }
    Ok(())
}
fn notify(tx: &Sender<Event>, hwnd: usize, event: Event) {
    if tx.send(event).is_ok() {
        unsafe {
            PostMessageW(hwnd as HWND, WAKE, 0, 0);
        }
    }
}
fn yes(enabled: bool) -> String {
    if enabled { "yes" } else { "no" }.into()
}
fn boolean(text: &str) -> Result<bool> {
    match text.trim().to_ascii_lowercase().as_str() {
        "yes" | "on" | "true" | "1" => Ok(true),
        "no" | "off" | "false" | "0" => Ok(false),
        _ => Err("Use yes or no for toggle fields.".into()),
    }
}

impl App {
    fn new(w: Window, data: Store, demo: bool) -> Self {
        let (sender, receiver) = mpsc::channel();
        let mut app = Self {
            w,
            data,
            demo,
            host: None,
            visible: vec![],
            teams: vec![],
            games: vec![],
            sessions: vec![],
            health: HashMap::new(),
            pending: VecDeque::new(),
            busy: HashSet::new(),
            launching: HashSet::new(),
            next_refresh: None,
            next_launch: Instant::now(),
            multi: vec![],
            sender,
            receiver,
            tray: false,
            timer: 0,
            signing_in: false,
            checking: false,
            restart: None,
        };
        if demo {
            for (i, a) in app.data.accounts.iter().take(10).enumerate() {
                app.sessions.push(Session {
                    id: id(a).into(),
                    game: format!("Sample game {}", i + 1),
                    client: None,
                    join: Join {
                        place: 10000 + i as u64,
                        ..Join::default()
                    },
                });
            }
            w.status("Offline demo    •    Synthetic accounts and clients only");
        } else {
            app.multi = launch::multi(flag(&app.data.settings["AllowMultipleInstances"], true));
            app.tray = w.tray(true);
            app.refresh();
            if let Err(e) = app.apply_api() {
                w.status(&e)
            }
        }
        match theme::Theme::load(&app.data.root, string(&app.data.settings["ThemeName"])) {
            Ok(t) => w.theme(t),
            Err(e) => {
                w.theme(theme::Theme::builtin(false));
                w.status(&format!("Using Dark. {e}"));
            }
        }
        let tab = match string(&app.data.settings["JoinMode"]) {
            "Recents" => 1,
            "Servers" => 2,
            "PlayerFinder" => 3,
            _ => 0,
        };
        w.send(TAB, CB_SETCURSEL, tab, 0);
        app.rebuild(&[]);
        app.refresh_games();
        app.draw_sessions("Running");
        app.quick_label();
        if app.data.accounts.is_empty() {
            w.status("Add an account to get started.")
        }
        app
    }

    fn selected(&self) -> Vec<String> {
        let count = self.w.send(ACCOUNTS, LB_GETSELCOUNT, 0, 0);
        if count <= 0 {
            return vec![];
        }
        let mut indices = vec![0i32; count as usize];
        self.w.send(
            ACCOUNTS,
            LB_GETSELITEMS,
            indices.len(),
            indices.as_mut_ptr() as isize,
        );
        indices
            .into_iter()
            .filter_map(|n| self.visible.get(n as usize))
            .filter_map(|&i| self.data.accounts.get(i))
            .map(|a| id(a).to_owned())
            .collect()
    }
    fn one(&self) -> Result<String> {
        let selection = self.selected();
        if selection.len() != 1 {
            return Err("Select one account.".into());
        }
        Ok(selection[0].clone())
    }
    fn account(&self, key: &str) -> Result<&Value> {
        self.data
            .accounts
            .iter()
            .find(|a| id(a) == key)
            .ok_or_else(|| "Account is no longer in the list.".into())
    }
    fn label(&self, a: &Value) -> String {
        let state = if string(&a["SecurityToken"]).is_empty() {
            "!"
        } else if self.sessions.iter().any(|s| s.id == id(a)) {
            "▶"
        } else {
            match self.health.get(id(a)) {
                Some(true) => "✓",
                Some(false) => "!",
                None => "·",
            }
        };
        let alias = string(&a["Alias"]);
        if alias.is_empty() {
            format!(" {state}   {}", name(a))
        } else {
            format!(" {state}   {}   —   {alias}", name(a))
        }
    }
    fn rebuild(&mut self, selection: &[String]) {
        let team = self
            .teams
            .get(self.w.choice(TEAM))
            .cloned()
            .unwrap_or_default();
        self.teams = vec!["All Accounts".into()];
        for category in self.data.settings["Categories"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .chain(self.data.accounts.iter().flat_map(categories))
        {
            if !category.trim().is_empty()
                && !self.teams.iter().any(|t| t.eq_ignore_ascii_case(category))
            {
                self.teams.push(category.into())
            }
        }
        let index = self.teams.iter().position(|n| n == &team).unwrap_or(0);
        self.w.combo(TEAM, &self.teams, index);
        self.filter(selection);
    }
    fn filter(&mut self, selection: &[String]) {
        let query = self.w.get(SEARCH).to_lowercase();
        let team = self.w.choice(TEAM);
        let category = self.teams.get(team);
        self.visible = self
            .data
            .accounts
            .iter()
            .enumerate()
            .filter(|(_, a)| {
                (team == 0
                    || categories(a).any(|c| category.is_some_and(|t| c.eq_ignore_ascii_case(t))))
                    && (query.is_empty()
                        || name(a).to_lowercase().contains(&query)
                        || string(&a["Alias"]).to_lowercase().contains(&query)
                        || string(&a["Note"]).to_lowercase().contains(&query))
            })
            .map(|(i, _)| i)
            .collect();
        self.w.list(
            ACCOUNTS,
            self.visible
                .iter()
                .map(|&i| self.label(&self.data.accounts[i])),
        );
        for (n, &i) in self.visible.iter().enumerate() {
            if selection.iter().any(|s| s == id(&self.data.accounts[i])) {
                self.w.send(ACCOUNTS, LB_SETSEL, 1, n as isize);
            }
        }
        self.w.set(
            COUNT,
            &format!(
                "Search accounts     {} / {}",
                self.visible.len(),
                self.data.accounts.len()
            ),
        );
    }
    fn refresh_row(&self, key: &str) {
        if let Some(pos) = self
            .visible
            .iter()
            .position(|&i| id(&self.data.accounts[i]) == key)
        {
            let row = self.label(&self.data.accounts[self.visible[pos]]);
            self.w.update_account(pos, row);
        }
    }
    fn draw_sessions(&self, state: &str) {
        let selected = self.w.index(SESSIONS);
        self.w.list(
            SESSIONS,
            self.sessions.iter().map(|s| {
                let label = self.account(&s.id).map(name).unwrap_or("Unknown");
                let status = s.client.as_ref().map(Client::status).unwrap_or(state);
                let pid = s
                    .client
                    .as_ref()
                    .map(|c| format!("    PID {}", c.pid))
                    .unwrap_or_default();
                format!("  {label}       {}       {status}{pid}", s.game)
            }),
        );
        if selected < self.sessions.len() {
            self.w.send(SESSIONS, LB_SETCURSEL, selected, 0);
        }
    }
    fn quick_label(&self) {
        let q = number(&self.data.settings["QuickJoinPlaceId"]);
        self.w.set(
            QUICK,
            &if q == 0 {
                "Quick join".into()
            } else {
                format!("Quick join   ·   {q}")
            },
        );
    }
    fn refresh_games(&mut self) {
        let tab = self.w.choice(TAB);
        self.games.clear();
        if tab < 2 {
            let key = if tab == 0 { "Favorites" } else { "Recents" };
            for g in self.data.settings[key].as_array().into_iter().flatten() {
                let place = number(&g["PlaceId"]);
                self.games.push((
                    format!("{}      {place}", string(&g["Name"])),
                    Join {
                        place,
                        ..Join::default()
                    },
                ));
            }
        }
        self.w.set(
            FETCH,
            match tab {
                2 => "Servers",
                3 => "Find",
                _ => "Refresh",
            },
        );
        self.w.set(
            BELOW,
            match tab {
                2 => "Smallest joinable servers appear first.",
                3 => "Enter usernames or IDs above.",
                0 if self.games.is_empty() => "Enter a place above and click Favorite to save it.",
                1 if self.games.is_empty() => "Games you join will appear here.",
                _ => "Double-click a game to join.",
            },
        );
        unsafe {
            ShowWindow(
                GetDlgItem(self.w.0, HISTORY),
                if tab == 3 { SW_SHOW } else { SW_HIDE },
            );
            ShowWindow(
                GetDlgItem(self.w.0, QUERY),
                if tab == 3 { SW_SHOW } else { SW_HIDE },
            );
            ShowWindow(
                GetDlgItem(self.w.0, FORGET),
                if tab < 2 { SW_SHOW } else { SW_HIDE },
            );
        }
        self.draw_games();
    }
    fn draw_games(&self) {
        self.w.list(
            RESULTS,
            self.games.iter().map(|(label, _)| format!("  {label}")),
        );
        if !self.games.is_empty() {
            self.w.send(RESULTS, LB_SETCURSEL, 0, 0);
        }
    }
    fn current(&self) -> Result<Join> {
        Join::parse(&self.w.get(PLACE), &self.w.get(JOB))
    }
    fn game_name(&self, place: u64) -> String {
        for key in ["Favorites", "Recents"] {
            if let Some(game) = self.data.settings[key]
                .as_array()
                .into_iter()
                .flatten()
                .find(|g| number(&g["PlaceId"]) == place)
            {
                return string(&game["Name"]).to_owned();
            }
        }
        format!("Place {place}")
    }
    fn launch_selected(&mut self, request: Join) -> Result<()> {
        let targets = self.selected();
        if targets.is_empty() {
            return Err("Select at least one account.".into());
        }
        if request.place == 0 {
            return Err("That player is not in a joinable place.".into());
        }
        if !flag(&self.data.settings["AllowMultipleInstances"], true)
            && (targets.len() > 1 || self.sessions.iter().any(|s| !targets.contains(&s.id)))
        {
            return Err("Multiple instances are disabled in Settings.".into());
        }
        for key in targets.into_iter().rev() {
            if self.sessions.iter().any(|s| {
                s.id == key
                    && s.join.place == request.place
                    && s.join.job == request.job
                    && s.join.link == request.link
                    && s.join.access == request.access
                    && s.join.follow == request.follow
            }) {
                self.w.status("Already in this game.");
                continue;
            }
            if self.demo {
                self.stop(&key);
                self.sessions.push(Session {
                    id: key.clone(),
                    game: self.game_name(request.place),
                    client: None,
                    join: request.clone(),
                });
                self.refresh_row(&key);
                self.draw_sessions("Running");
            } else {
                self.cancel_launch(&key);
                self.pending
                    .push_front((key, Action::Launch(request.clone()), false));
                self.w.status("Preparing launch…");
            }
        }
        Ok(())
    }
    fn cancel_launch(&mut self, key: &str) {
        self.launching.remove(key);
        self.pending
            .retain(|(id, a, _)| id != key || !matches!(a, Action::Launch(_)));
    }
    fn stop(&mut self, key: &str) {
        self.sessions.retain(|s| s.id != key);
        self.refresh_row(key);
        self.draw_sessions("Running");
    }
    fn refresh(&mut self) {
        let minutes = number(&self.data.settings["CookieRefreshMinutes"]);
        self.next_refresh = (minutes > 0)
            .then(|| Instant::now() + Duration::from_secs(minutes.clamp(5, 525600) * 60));
        for a in &self.data.accounts {
            if string(&a["SecurityToken"]).is_empty() {
                continue;
            }
            if !self.busy.contains(id(a)) && !self.pending.iter().any(|(k, _, _)| k == id(a)) {
                self.pending
                    .push_back((id(a).to_owned(), Action::Check, true));
            }
        }
    }
    fn request(&mut self, key: String, action: Action) -> Result<()> {
        if self.demo {
            return Err("This feature requires a signed-in account.".into());
        }
        if string(&self.account(&key)?["SecurityToken"]).is_empty() {
            return Err("Sign in to this imported account first.".into());
        }
        self.pending.push_front((key, action, false));
        self.w.status("Contacting Roblox…");
        Ok(())
    }

    fn pump(&mut self) {
        while self.busy.len() < 4 {
            let Some(pos) = self.pending.iter().position(|(key, action, _)| {
                !self.busy.contains(key)
                    && (!matches!(action, Action::Launch(_)) || Instant::now() >= self.next_launch)
            }) else {
                break;
            };
            let (key, action, quiet) = self.pending.remove(pos).unwrap();
            let Ok(account) = self.account(&key) else {
                continue;
            };
            let session = string(&account["SecurityToken"]).to_owned();
            if session.is_empty() {
                self.w
                    .status("Double-click the imported account to sign in first.");
                continue;
            }
            if matches!(action, Action::Launch(_)) {
                self.launching.insert(key.clone());
                self.next_launch = Instant::now() + Duration::from_secs(2);
            }
            self.start_request(key, action, session, quiet);
        }
        let ms = if !self.pending.is_empty() {
            250
        } else if !self.sessions.is_empty() {
            2000
        } else if self.next_refresh.is_some() {
            30000
        } else {
            0
        };
        if self.timer != ms {
            unsafe {
                KillTimer(self.w.0, 1);
                if ms > 0 {
                    SetTimer(self.w.0, 1, ms, None);
                }
            }
            self.timer = ms;
        }
    }
    fn start_request(&mut self, key: String, action: Action, mut session: String, quiet: bool) {
        let login = matches!(action, Action::Login);
        self.busy.insert(key.clone());
        let tx = self.sender.clone();
        let hwnd = self.w.0 as usize;
        thread::spawn(move || {
            let value = Api::new(std::mem::take(&mut session)).and_then(|mut api| {
                let result = api.run(action);
                session = api.session;
                result
            });
            notify(
                &tx,
                hwnd,
                Event::Reply(Reply {
                    id: key,
                    login,
                    quiet,
                    session,
                    value,
                }),
            );
        });
    }
    fn browser(&mut self, key: String, login: bool) -> Result<()> {
        if self.demo {
            return Err("Browser disabled in the offline demo.".into());
        }
        if login && self.signing_in {
            return Err("A sign-in is already open.".into());
        }
        if !key.is_empty() && self.busy.contains(&key) {
            return Err("This account is busy. Try again shortly.".into());
        }
        let profile = self.data.root.join("webview").join("rust").join(if login {
            store::guid()
        } else {
            key.clone()
        });
        let session = if login {
            self.signing_in = true;
            None
        } else {
            let token = string(&self.account(&key)?["SecurityToken"]);
            if token.is_empty() {
                return Err("Sign in to the imported account first.".into());
            }
            Some(token.to_owned())
        };
        let tx = self.sender.clone();
        let hwnd = self.w.0 as usize;
        thread::spawn(move || {
            let result = browser::open(profile.clone(), session, false);
            if login || result.is_err() {
                notify(
                    &tx,
                    hwnd,
                    Event::Browser(if login { key } else { "browser".into() }, result),
                );
            }
            if login {
                for _ in 0..40 {
                    if fs::remove_dir_all(&profile).is_ok() || !profile.exists() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(150));
                }
            }
        });
        Ok(())
    }
    fn receive(&mut self, event: Event) -> Result<()> {
        let reply = match event {
            Event::Release(result) => {
                self.checking = false;
                match result? {
                    None => self.w.info(&format!(
                        "MultiRoblox Rust {} is up to date.",
                        update::VERSION
                    )),
                    Some(release) => {
                        let message = format!("Install MultiRoblox Rust {} from GitHub and restart?\nCurrent version {}",release.tag,update::VERSION);
                        if self.w.confirm(&message) {
                            self.ensure_idle()?;
                            self.checking = true;
                            self.w.status("Downloading and verifying the Rust update…");
                            let tx = self.sender.clone();
                            let hwnd = self.w.0 as usize;
                            thread::spawn(move || {
                                notify(&tx, hwnd, Event::Download(release.download()))
                            });
                            return Ok(());
                        }
                    }
                }
                self.w.status("Update check finished.");
                return Ok(());
            }
            Event::Download(result) => {
                self.checking = false;
                let bytes = result?;
                self.ensure_idle()?;
                self.restart = Some(bytes);
                return Ok(());
            }
            Event::Call((cmd, tx), time) => {
                if time.elapsed().as_secs() < 7 {
                    let _ = tx.send(self.handle_api(cmd));
                }
                return Ok(());
            }
            Event::Browser(key, result) => {
                if key != "browser" {
                    self.signing_in = false
                }
                if let Some(session) = result? {
                    if self.busy.contains(&key) {
                        return Err("Account is busy. Try signing in again.".into());
                    }
                    self.signing_in = true;
                    self.start_request(key, Action::Login, session, false);
                }
                return Ok(());
            }
            Event::Reply(r) => r,
        };
        let Reply {
            id: key,
            login,
            quiet,
            session,
            value,
        } = reply;
        self.busy.remove(&key);
        let may_launch = self.launching.remove(&key);
        if login {
            self.signing_in = false
        }
        if login {
            let Output::User(user) = value? else {
                return Err("Sign-in failed".into());
            };
            let uid = number(&user["id"]);
            if !key.is_empty() && number(&self.account(&key)?["UserId"]) != uid {
                return Err("Sign in as the selected account.".into());
            }
            let mut a = self
                .data
                .accounts
                .iter()
                .find(|a| number(&a["UserId"]) == uid)
                .cloned()
                .unwrap_or_else(|| store::account(string(&user["name"]), uid, &session));
            let new_id = id(&a).to_owned();
            if self.busy.contains(&new_id) {
                return Err("That account is busy. Retry after refresh.".into());
            }
            a["SecurityToken"] = json!(session);
            a["Username"] = user["name"].clone();
            a["DisplayName"] = user["displayName"].clone();
            self.data.edit_accounts(|rows| {
                if let Some(old) = rows.iter_mut().find(|a| id(a) == new_id) {
                    *old = a
                } else {
                    rows.push(a)
                }
            })?;
            self.health.insert(new_id.clone(), true);
            silent(|| self.w.set(SEARCH, ""));
            self.w.send(TEAM, CB_SETCURSEL, 0, 0);
            self.rebuild(&[new_id]);
            self.w.status("Signed in.");
            return Ok(());
        }
        let Ok(a) = self.account(&key) else {
            return Ok(());
        };
        if !session.is_empty() && string(&a["SecurityToken"]) != session {
            self.data.edit_accounts(|rows| {
                rows.iter_mut().find(|a| id(a) == key).unwrap()["SecurityToken"] = json!(session)
            })?;
        }
        let result = match value {
            Ok(v) => v,
            Err(msg) => {
                if msg.starts_with("Session expired") {
                    self.health.insert(key.clone(), false);
                    self.refresh_row(&key);
                }
                if !quiet {
                    return Err(msg);
                }
                return Ok(());
            }
        };
        match result {
            Output::User(user) => {
                let a = self.account(&key)?;
                if number(&a["UserId"]) != 0 && a["UserId"] != user["id"] {
                    return Err("Account identity mismatch. Sign in again.".into());
                }
                if a["Username"] != user["name"] || a["UserId"] != user["id"] {
                    self.data.edit_accounts(|rows| {
                        let a = rows.iter_mut().find(|a| id(a) == key).unwrap();
                        a["Username"] = user["name"].clone();
                        a["UserId"] = user["id"].clone();
                        a["DisplayName"] = user["displayName"].clone();
                    })?;
                }
                self.health.insert(key.clone(), true);
                self.refresh_row(&key);
                if !quiet {
                    self.w.status("Session verified.")
                }
            }
            Output::Launch(join, ticket) => {
                if !may_launch {
                    return Ok(());
                }
                if !flag(&self.data.settings["AllowMultipleInstances"], true)
                    && self.sessions.iter().any(|s| s.id != key)
                {
                    return Err("Multiple clients disabled.".into());
                }
                let tracker = number(&self.account(&key)?["BrowserTrackerId"]);
                let label = name(self.account(&key)?).to_owned();
                let place = join.place;
                let title = self.game_name(place);
                launch::player(&self.data.settings)?;
                self.stop(&key);
                let client = Client::launch(
                    &self.data.settings,
                    join.clone(),
                    &ticket,
                    tracker,
                    self.sessions.len() as i32,
                )?;
                self.sessions.push(Session {
                    id: key.clone(),
                    game: title.clone(),
                    client: Some(client),
                    join: join.clone(),
                });
                self.draw_sessions("Running");
                self.refresh_row(&key);
                self.w.status(&format!("Launched {label} into {title}."));
                self.data.edit_accounts(|rows| {
                    if let Some(a) = rows.iter_mut().find(|a| id(a) == key) {
                        a["SavedPlaceId"] = json!(place.to_string());
                        a["SavedJobId"] = json!(join.job);
                        a["LastUsed"] = json!(store::now());
                    }
                })?;
                self.data.game("Recents", place, &title, false)?;
                if self.w.choice(TAB) == 1 {
                    self.refresh_games()
                }
                if title.starts_with("Place ") {
                    self.pending.push_back((key, Action::Name(place), true))
                }
            }
            Output::Name(place, title) => {
                for session in &mut self.sessions {
                    if session.join.place == place {
                        session.game = title.clone()
                    }
                }
                self.draw_sessions("Running");
                if let Some(games) = self.data.settings["Recents"].as_array_mut() {
                    if let Some(game) = games.iter_mut().find(|g| number(&g["PlaceId"]) == place) {
                        game["Name"] = json!(title);
                        self.data.save_settings()?;
                        if self.w.choice(TAB) == 1 {
                            self.refresh_games()
                        }
                    }
                }
            }
            Output::Servers(_) if self.w.choice(TAB) != 2 => return Ok(()),
            Output::Players(_) if self.w.choice(TAB) != 3 => return Ok(()),
            Output::Servers(rows) | Output::Players(rows) => {
                self.games = rows;
                self.draw_games();
                self.w.status(&format!(
                    "{} results. Double-click a joinable row to launch.",
                    self.games.len()
                ));
            }
            Output::Info(text) => {
                self.w.status("Done.");
                self.w.info(&text);
            }
        }
        Ok(())
    }

    fn edit(&mut self) -> Result<()> {
        let key = self.one()?;
        let a = self.account(&key)?;
        let Some(fields) = self.w.form(
            &format!("Edit {}", name(a)),
            &[
                ("Alias", string(&a["Alias"]).into()),
                ("Description", string(&a["Note"]).into()),
                (
                    "Categories, separated by commas",
                    categories(a).collect::<Vec<_>>().join(", "),
                ),
            ],
        ) else {
            return Ok(());
        };
        let groups = store::groups(&fields[2]);
        self.data.edit_accounts(|rows| {
            let a = rows.iter_mut().find(|a| id(a) == key).unwrap();
            a["Alias"] = json!(fields[0].trim());
            a["Note"] = json!(fields[1]);
            a["Categories"] = groups;
            a["Group"] = json!("");
        })?;
        self.rebuild(&[key]);
        Ok(())
    }
    fn handle_api(&mut self, cmd: crate::control::Command) -> Result<Value> {
        use crate::control::Command::*;
        let lookup = |label: &str| {
            self.data
                .accounts
                .iter()
                .find(|a| name(a).eq_ignore_ascii_case(label))
                .map(|a| id(a).to_owned())
                .ok_or("Unknown username")
        };
        match cmd {
            Accounts=>Ok(Value::Array(self.data.accounts.iter().map(|a|json!({
                "Username":a["Username"],"DisplayName":a["DisplayName"],"UserId":a["UserId"],
                "Categories":a["Categories"],"Note":a["Note"]
            })).collect())),
            Instances=>Ok(Value::Array(self.sessions.iter().map(|s|json!({
                "AccountLabel":self.account(&s.id).map(name).unwrap_or(""),"PlaceId":s.join.place,"JobId":s.join.job,
                "State":s.client.as_ref().map(Client::status),"Pid":s.client.as_ref().map(|c|c.pid)
            })).collect())),
            Terminate(user)=>{let key=lookup(&user)?;self.cancel_launch(&key);self.stop(&key);Ok(json!("closed"))}
            Launch(user,join)=>{
                let key=lookup(&user)?;
                if !flag(&self.data.settings["AllowMultipleInstances"],true)&&self.sessions.iter().any(|s|s.id!=key){
                    return Err("Multiple clients disabled".into())
                }
                self.cancel_launch(&key);
                self.request(key,Action::Launch(join))?;Ok(json!("queued"))
            }
        }
    }
    fn apply_api(&mut self) -> Result<()> {
        self.host = None;
        if !self.demo && self.data.settings["WebApiEnabled"] == true {
            let tx = self.sender.clone();
            let hwnd = self.w.0 as usize;
            let port = self.data.settings["WebApiPort"].as_u64().unwrap_or(7963);
            let port = u16::try_from(port).map_err(|_| "Invalid port")?;
            self.host = Some(crate::control::Host::listen(
                port,
                string(&self.data.settings["WebApiKey"]).into(),
                move |call| notify(&tx, hwnd, Event::Call(call, Instant::now())),
            )?);
        }
        Ok(())
    }
    fn api_settings(&mut self) -> Result<()> {
        if self.demo {
            return Err("Local API is disabled in demo mode.".into());
        }
        let s = &self.data.settings;
        let Some(v) = self.w.form(
            "Loopback control API",
            &[
                (
                    "Enable localhost API (yes/no)",
                    yes(s["WebApiEnabled"] == true),
                ),
                ("Port", s["WebApiPort"].as_u64().unwrap_or(7963).to_string()),
                (
                    "API key (sent in the Key header)",
                    string(&s["WebApiKey"]).to_owned(),
                ),
            ],
        ) else {
            return Ok(());
        };
        let enabled = boolean(&v[0])?;
        if enabled && v[2].trim().is_empty() {
            return Err("Set an API key to enable the API.".into());
        }
        let port = v[1]
            .parse::<u16>()
            .ok()
            .filter(|n| *n > 0)
            .ok_or("Enter a valid port.")?;
        let old = s.clone();
        self.data.settings["WebApiEnabled"] = json!(enabled);
        self.data.settings["WebApiPort"] = json!(port);
        self.data.settings["WebApiKey"] = json!(v[2].trim());
        if let Err(e) = self.apply_api().and_then(|_| self.data.save_settings()) {
            self.data.settings = old;
            let _ = self.apply_api();
            return Err(e);
        }
        self.w.status(if enabled {
            "Local API running."
        } else {
            "Local API stopped."
        });
        Ok(())
    }
    fn settings(&mut self) -> Result<()> {
        let s = &self.data.settings;
        let Some(values) = self.w.form(
            "Settings",
            &[
                (
                    "Allow multiple clients (yes/no)",
                    yes(flag(&s["AllowMultipleInstances"], true)),
                ),
                (
                    "Minimize to tray on close (yes/no)",
                    yes(s["CloseToTray"] == true),
                ),
                (
                    "Double-click account to quick join (yes/no)",
                    yes(flag(&s["DoubleClickToQuickJoin"], true)),
                ),
                (
                    "Session refresh interval in minutes (0 disables timer)",
                    number(&s["CookieRefreshMinutes"]).to_string(),
                ),
                (
                    "RobloxPlayerBeta.exe path (blank for automatic)",
                    string(&s["RobloxPlayerPathOverride"]).to_owned(),
                ),
                (
                    "FPS limit (blank for default, 0 for uncapped)",
                    if s["FpsUnlockerEnabled"] == true {
                        number(&s["FpsUnlockerTarget"]).to_string()
                    } else {
                        String::new()
                    },
                ),
                (
                    "Rejoin after an unexpected exit (yes/no)",
                    yes(s["AutoRelaunchOnDisconnect"] == true),
                ),
            ],
        ) else {
            return Ok(());
        };
        let mut updated = s.clone();
        updated["AllowMultipleInstances"] = json!(boolean(&values[0])?);
        updated["CloseToTray"] = json!(boolean(&values[1])?);
        updated["DoubleClickToQuickJoin"] = json!(boolean(&values[2])?);
        updated["CookieRefreshMinutes"] = json!(values[3]
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|m| *m <= 525600)
            .ok_or("Invalid refresh interval")?);
        updated["RobloxPlayerPathOverride"] = json!(values[4].trim());
        updated["FpsUnlockerEnabled"] = json!(!values[5].trim().is_empty());
        if updated["FpsUnlockerEnabled"] == true {
            updated["FpsUnlockerTarget"] = json!(values[5]
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|n| *n <= 10000)
                .ok_or("Invalid FPS limit")?)
        }
        updated["AutoRelaunchOnDisconnect"] = json!(boolean(&values[6])?);
        self.data.settings = updated;
        self.data.save_settings()?;
        if !self.demo {
            self.multi = launch::multi(self.data.settings["AllowMultipleInstances"] == true);
            self.refresh();
        }
        self.w.status("Settings saved.");
        Ok(())
    }
    fn utilities(&mut self) -> Result<()> {
        let key = self.one()?;
        let choices = [
            ("description", "Change profile description"),
            ("join", "Join group"),
            ("leave", "Leave group"),
            ("block", "Block user"),
            ("unblock", "Unblock user"),
            ("logout", "Sign out other sessions"),
        ];
        let n = self.w.popup(
            &choices
                .iter()
                .enumerate()
                .map(|(i, (_, label))| ((i + 1) as i32, *label))
                .collect::<Vec<_>>(),
        );
        if n == 0 {
            return Ok(());
        }
        let (kind, label) = choices[n as usize - 1];
        let mut value = String::new();
        if kind != "logout" {
            let prompt = match kind {
                "description" => "New profile description",
                "join" | "leave" => "Group ID",
                _ => "User ID",
            };
            let Some(fields) = self.w.form(label, &[(prompt, value)]) else {
                return Ok(());
            };
            value = fields[0].clone();
        }
        if self.w.confirm(&format!(
            "{} · {label}?\n{value}",
            name(self.account(&key)?)
        )) {
            self.request(key, Action::Utility(kind, value))?
        }
        Ok(())
    }

    fn ensure_idle(&self) -> Result<()> {
        if !self.sessions.is_empty()
            || self.signing_in
            || !self.busy.is_empty()
            || !self.pending.is_empty()
        {
            return Err(
                "Leave running games and wait for account activity to finish before updating."
                    .into(),
            );
        }
        Ok(())
    }

    fn transfer(&mut self, action: i32) -> Result<()> {
        if self.demo {
            return Err("File transfer is disabled in demo mode.".into());
        }
        let Some(path) = self.w.file(action == BACKUP, action == IMPORT)? else {
            return Ok(());
        };
        if action == BACKUP {
            self.data.backup(&path)?;
            self.w.status(
                "Encrypted account backup saved. Restore with this Windows account on this PC.",
            );
            return Ok(());
        }
        let rows = self.data.additions(&path, action == IMPORT)?;
        if rows.is_empty() {
            return Err("No new accounts with a valid user ID were found.".into());
        }
        let note = if action == IMPORT {
            "Sign in to each imported account through Roblox."
        } else {
            "Only restore backups you trust."
        };
        if self.w.confirm(&format!(
            "Add {} accounts? Existing accounts will be skipped.\n{note}",
            rows.len()
        )) {
            let keys = rows.iter().map(|a| id(a).to_owned()).collect::<Vec<_>>();
            self.data.edit_accounts(|a| a.extend(rows))?;
            silent(|| self.w.set(SEARCH, ""));
            self.w.send(TEAM, CB_SETCURSEL, 0, 0);
            self.rebuild(&keys);
            if action == RESTORE {
                self.refresh();
            }
            self.w
                .status(&format!("Added {} accounts. {note}", keys.len()));
        }
        Ok(())
    }

    fn choose_theme(&mut self) -> Result<()> {
        let names = theme::names(&self.data.root);
        let mut entries = names
            .iter()
            .enumerate()
            .map(|(i, s)| ((i + 100) as i32, s.as_str()))
            .collect::<Vec<_>>();
        entries.extend([(0, ""), (THEMES_DIR, "Open themes folder")]);
        let choice = self.w.popup(&entries);
        if choice == THEMES_DIR {
            let dir = self.data.root.join("themes");
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            return shell(&dir.to_string_lossy());
        }
        if choice >= 100 {
            let selected = &names[(choice - 100) as usize];
            let colors = theme::Theme::load(&self.data.root, selected)?;
            self.data.settings["ThemeName"] = json!(selected);
            self.data.save_settings()?;
            self.w.theme(colors);
            self.w.status(&format!("Theme applied · {selected}"));
        }
        Ok(())
    }

    fn history(&mut self) -> Result<()> {
        let queries = self.data.settings["RecentFinderQueries"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .take(15)
            .collect::<Vec<_>>();
        if queries.is_empty() {
            return Err("No recent player searches.".into());
        }
        let mut entries = queries
            .iter()
            .enumerate()
            .map(|(i, s)| ((i + 1) as i32, *s))
            .collect::<Vec<_>>();
        entries.extend([(0, ""), (HISTORY, "Clear search history")]);
        match self.w.popup(&entries) {
            0 => (),
            HISTORY => {
                self.data.settings["RecentFinderQueries"] = json!([]);
                self.data.save_settings()?;
                self.w.set(QUERY, "");
            }
            n => self.w.set(QUERY, queries[n as usize - 1]),
        }
        Ok(())
    }

    fn tick(&mut self) {
        if self.next_refresh.is_some_and(|t| Instant::now() >= t) {
            self.refresh()
        }
        let mut closed = vec![];
        let mut changed = false;
        for s in &mut self.sessions {
            if let Some(c) = s.client.as_mut() {
                let before = c.status() == "Running";
                if !c.alive() {
                    closed.push((s.id.clone(), s.join.clone(), c.unexpected_exit()))
                }
                changed |= before != (c.status() == "Running");
            }
        }
        for (key, join, unexpected) in closed {
            self.stop(&key);
            if unexpected
                && self.data.settings["AutoRelaunchOnDisconnect"] == true
                && !self.launching.contains(&key)
                && !self
                    .pending
                    .iter()
                    .any(|(k, action, _)| k == &key && matches!(action, Action::Launch(_)))
            {
                self.pending.push_back((key, Action::Launch(join), false));
            }
        }
        if changed {
            self.draw_sessions("Running")
        }
    }
    fn command(&mut self, action: i32, code: u32) -> Result<bool> {
        let w = self.w;
        match action {
            TICK => self.tick(),
            SEARCH | TEAM => self.filter(&self.selected()),
            ACCOUNTS if code == LBN_DBLCLK => {
                let key = self.one()?;
                if self.health.get(&key) == Some(&false)
                    || string(&self.account(&key)?["SecurityToken"]).is_empty()
                {
                    self.browser(key, true)?
                } else if flag(&self.data.settings["DoubleClickToQuickJoin"], true) {
                    return self.command(QUICK, 0);
                }
            }
            ACCOUNTS => {
                if let Ok(key) = self.one() {
                    let a = self.account(&key)?;
                    if !string(&a["SavedPlaceId"]).is_empty() {
                        w.set(PLACE, string(&a["SavedPlaceId"]));
                        w.set(JOB, string(&a["SavedJobId"]));
                    }
                    w.status(&format!("{}    {}", name(a), string(&a["Note"])));
                }
            }
            TAB => {
                self.refresh_games();
                self.data.settings["JoinMode"] =
                    json!(["Favorites", "Recents", "Servers", "PlayerFinder"]
                        .get(w.choice(TAB))
                        .unwrap_or(&"Favorites"));
                self.data.save_settings()?;
            }
            HISTORY => self.history()?,
            GRID => {
                let selection = self.selected();
                edit_grid(w, &mut self.data)?;
                self.rebuild(&selection);
            }
            BACKUP | RESTORE | IMPORT => self.transfer(action)?,
            ADD => self.browser(String::new(), true)?,
            SIGN_IN => self.browser(self.one()?, true)?,
            BROWSER => self.browser(self.one()?, false)?,
            PROFILE => self.request(self.one()?, Action::Profile)?,
            UTILITY => self.utilities()?,
            CHECK => {
                let selected = self.selected();
                if selected.is_empty() && !self.demo {
                    self.refresh();
                    w.status("Refreshing all accounts…")
                } else {
                    for key in selected {
                        self.request(key, Action::Check)?
                    }
                }
            }
            EDIT => self.edit()?,
            REMOVE => {
                let keys = self.selected();
                if keys.is_empty() {
                    return Err("Select one or more accounts.".into());
                }
                if keys.iter().any(|key| {
                    self.busy.contains(key) || self.sessions.iter().any(|s| &s.id == key)
                }) {
                    return Err("Wait for pending actions and leave running games first.".into());
                }
                if w.confirm(&format!(
                    "Remove {} selected account(s) from this PC?",
                    keys.len()
                )) {
                    self.data
                        .edit_accounts(|rows| rows.retain(|a| !keys.iter().any(|k| k == id(a))))?;
                    self.pending.retain(|(k, _, _)| !keys.contains(k));
                    for key in &keys {
                        self.health.remove(key);
                    }
                    self.rebuild(&[]);
                }
            }
            UP | DOWN => {
                let key = self.one()?;
                let pos = self
                    .data
                    .accounts
                    .iter()
                    .position(|a| id(a) == key)
                    .ok_or("Unknown account")?;
                let to = if action == UP {
                    pos.saturating_sub(1)
                } else {
                    (pos + 1).min(self.data.accounts.len() - 1)
                };
                if pos != to {
                    self.data.edit_accounts(|rows| rows.swap(pos, to))?;
                    self.rebuild(&[key]);
                }
            }
            MORE => {
                let choice = w.popup(&[
                    (PROFILE, "Account overview"),
                    (SIGN_IN, "Sign in again"),
                    (UTILITY, "Account actions…"),
                    (0, ""),
                    (BACKUP, "Save encrypted account backup…"),
                    (RESTORE, "Restore missing accounts from backup…"),
                    (IMPORT, "Import account details from RAM JSON…"),
                    (0, ""),
                    (DATA, "Open data folder"),
                    (UPDATE, "Check for Rust updates…"),
                    (WEB_API, "Local control API…"),
                ]);
                if choice != 0 {
                    return self.command(choice, 0);
                }
            }
            WEB_API => self.api_settings()?,
            SETTINGS => self.settings()?,
            DATA => shell(&self.data.root.to_string_lossy())?,
            UPDATE => {
                if self.demo {
                    return Err("Updates are disabled in demo mode.".into());
                }
                if self.checking {
                    return Err("An update check is already running.".into());
                }
                self.checking = true;
                w.status("Checking GitHub for Rust updates…");
                let tx = self.sender.clone();
                let hwnd = w.0 as usize;
                thread::spawn(move || notify(&tx, hwnd, Event::Release(update::latest())));
            }
            THEME => self.choose_theme()?,
            JOIN => self.launch_selected(self.current()?)?,
            QUICK => {
                let place = number(&self.data.settings["QuickJoinPlaceId"]);
                if place == 0 {
                    return Err("Enter a place and choose Set quick join first.".into());
                }
                self.launch_selected(Join {
                    place,
                    ..Join::default()
                })?;
            }
            SET_QUICK => {
                let place = self.current()?.place;
                self.data.settings["QuickJoinPlaceId"] = json!(place);
                self.data.settings["QuickJoinName"] = json!(self.game_name(place));
                self.data.save_settings()?;
                self.quick_label();
            }
            FAVORITE => {
                let place = self.current()?.place;
                if let Some(fields) =
                    w.form("Add favorite", &[("Game name", self.game_name(place))])
                {
                    self.data.game("Favorites", place, &fields[0], false)?;
                    w.send(TAB, CB_SETCURSEL, 0, 0);
                    self.refresh_games();
                }
            }
            FETCH => {
                let tab = w.choice(TAB);
                if tab < 2 {
                    self.refresh_games()
                } else {
                    let key = self
                        .selected()
                        .into_iter()
                        .next()
                        .or_else(|| self.data.accounts.first().map(|a| id(a).to_owned()))
                        .ok_or("Add an account first.")?;
                    let task = if tab == 2 {
                        Action::Servers(self.current()?.place)
                    } else {
                        let query = w.get(QUERY);
                        if query.trim().is_empty() {
                            return Err("Enter usernames or user IDs.".into());
                        }
                        let mut history = self.data.settings["RecentFinderQueries"]
                            .as_array()
                            .cloned()
                            .unwrap_or_default();
                        history.retain(|s| !string(s).eq_ignore_ascii_case(query.trim()));
                        history.truncate(14);
                        history.insert(0, json!(query.trim()));
                        self.data.settings["RecentFinderQueries"] = Value::Array(history);
                        self.data.save_settings()?;
                        Action::Find(query)
                    };
                    self.request(key, task)?;
                }
            }
            FORGET => {
                let join = &self
                    .games
                    .get(w.index(RESULTS))
                    .ok_or("Select a saved game.")?
                    .1;
                let tab = w.choice(TAB);
                if tab < 2 {
                    self.data.game(
                        if tab == 0 { "Favorites" } else { "Recents" },
                        join.place,
                        "",
                        true,
                    )?;
                    self.refresh_games();
                }
            }
            RESULTS if code != LBN_DBLCLK => (),
            RESULTS | LOAD => {
                let join = self
                    .games
                    .get(w.index(RESULTS))
                    .ok_or("Select a game or player first.")?
                    .1
                    .clone();
                if join.place == 0 {
                    return Err("That player has no joinable game.".into());
                }
                w.set(PLACE, &join.place.to_string());
                w.set(JOB, &join.job);
                if action == RESULTS {
                    self.launch_selected(join)?;
                }
            }
            LEAVE => {
                let key = self
                    .sessions
                    .get(w.index(SESSIONS))
                    .ok_or("Select a running instance.")?
                    .id
                    .clone();
                self.cancel_launch(&key);
                self.stop(&key);
            }
            ALL => {
                if (!self.sessions.is_empty()
                    || !self.launching.is_empty()
                    || self
                        .pending
                        .iter()
                        .any(|(_, a, _)| matches!(a, Action::Launch(_))))
                    && w.confirm(
                        "Cancel pending launches and close every client started by MultiRoblox?",
                    )
                {
                    self.launching.clear();
                    self.pending
                        .retain(|(_, a, _)| !matches!(a, Action::Launch(_)));
                    self.sessions.clear();
                    self.draw_sessions("Running");
                    self.filter(&self.selected());
                }
            }
            TRAY => unsafe {
                ShowWindow(w.0, SW_RESTORE);
                SetForegroundWindow(w.0);
            },
            CLOSE if self.tray && self.data.settings["CloseToTray"] == true => unsafe {
                ShowWindow(w.0, SW_HIDE);
            },
            CLOSE | EXIT
                if self.sessions.is_empty()
                    || self.demo
                    || w.confirm("Close the running clients and quit MultiRoblox?") =>
            {
                return Ok(true)
            }
            _ => (),
        }
        Ok(false)
    }
}

fn singleton() -> Result<OwnedHandle> {
    unsafe {
        let h = CreateMutexW(null(), 0, w!("Local\\MultiRoblox.SingleInstance"));
        let error = GetLastError();
        if h.is_null() {
            return Err("Could not acquire the MultiRoblox profile lock.".into());
        }
        let mutex = OwnedHandle::from_raw_handle(h);
        if error == ERROR_ALREADY_EXISTS {
            return Err(
                "MultiRoblox is already running. Quit the other copy before opening this one."
                    .into(),
            );
        }
        Ok(mutex)
    }
}

fn sample() -> Result<Store> {
    let mut data = Store::open(env::temp_dir().join(store::guid()))?;
    for i in 0..500 {
        let mut a = store::account(&format!("Player{i:04}"), i + 1, "synthetic");
        a["Categories"] = json!([format!("Team {:02}", i % 20 + 1)]);
        data.accounts.push(a)
    }
    Ok(data)
}

fn cycle(app: &mut App) -> Result<()> {
    for (query, team, expected) in [
        ("Player04", 0, 100),
        ("Player04", 2, 5),
        ("", 2, 25),
        ("", 0, 500),
    ] {
        silent(|| {
            app.w.set(SEARCH, query);
            app.w.send(TEAM, CB_SETCURSEL, team, 0);
        });
        app.filter(&[]);
        unsafe {
            RedrawWindow(app.w.0, null(), null_mut(), RDW_UPDATENOW | RDW_ALLCHILDREN);
        }
        if app.w.send(ACCOUNTS, LB_GETCOUNT, 0, 0) != expected {
            return Err("Filter count failed".into());
        }
    }
    for state in ["Launching", "Running"] {
        app.draw_sessions(state);
        unsafe {
            RedrawWindow(app.w.0, null(), null_mut(), RDW_UPDATENOW | RDW_ALLCHILDREN);
        }
        if app.w.send(SESSIONS, LB_GETCOUNT, 0, 0) != 10 {
            return Err("Session count failed".into());
        }
    }
    Ok(())
}

pub fn run() -> Result<()> {
    let bench = env::args().any(|a| a == "--benchmark");
    let demo = bench || env::args().any(|a| a == "--demo");
    let _mutex = if demo { None } else { Some(singleton()?) };
    let data = if demo {
        sample()?
    } else {
        Store::open(
            PathBuf::from(env::var_os("APPDATA").ok_or("Missing APPDATA")?).join("MultiRoblox"),
        )?
    };
    let window = Window::create(bench);
    let mut app = App::new(window, data, demo);
    unsafe {
        ShowWindow(window.0, if bench { SW_SHOWNOACTIVATE } else { SW_SHOW });
        RedrawWindow(
            window.0,
            null(),
            null_mut(),
            RDW_UPDATENOW | RDW_ALLCHILDREN,
        );
        if bench {
            let mut ticks = 0;
            QueryPerformanceCounter(&mut ticks);
            fs::write("ready.txt", ticks.to_string()).map_err(|e| e.to_string())?;
            SetTimer(window.0, 99, 4500, None);
        }
        app.pump();
        let mut msg = zeroed();
        'events: while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if bench && msg.message == WM_TIMER && msg.wParam == 99 {
                cycle(&mut app)?;
                let start = Instant::now();
                for _ in 0..10 {
                    cycle(&mut app)?;
                }
                fs::write("work.txt", start.elapsed().as_micros().to_string())
                    .map_err(|e| e.to_string())?;
                break;
            }
            if IsDialogMessageW(window.0, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            while let Some((id, code)) = pop() {
                match app.command(id, code) {
                    Ok(true) => break 'events,
                    Err(e) => window.status(&e),
                    _ => (),
                }
            }
            while let Ok(event) = app.receiver.try_recv() {
                if let Err(e) = app.receive(event) {
                    window.status(&e)
                }
                if app.restart.is_some() {
                    break 'events;
                }
            }
            app.pump();
        }
        if app.tray {
            window.tray(false);
        }
        DestroyWindow(window.0);
    }
    if let Some(bytes) = app.restart.take() {
        drop(app);
        drop(_mutex);
        return update::install(&bytes);
    }
    if demo {
        let _ = fs::remove_dir_all(&app.data.root);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn offline_window_actions() {
        let w = Window::create(true);
        let mut app = App::new(w, sample().unwrap(), true);
        cycle(&mut app).unwrap();
        w.send(ACCOUNTS, LB_SETSEL, 1, 101);
        w.send(ACCOUNTS, LB_SETSEL, 1, 102);
        assert_eq!(app.selected().len(), 2);
        w.set(PLACE, "998877");
        app.command(SET_QUICK, 0).unwrap();
        app.command(QUICK, 0).unwrap();
        assert_eq!(app.sessions.len(), 12);
        app.command(QUICK, 0).unwrap();
        assert_eq!(app.sessions.len(), 12);
        w.send(SESSIONS, LB_SETCURSEL, 11, 0);
        app.command(LEAVE, 0).unwrap();
        assert_eq!(app.sessions.len(), 11);
        assert_eq!(app.selected().len(), 2);
        let accounts = app.handle_api(crate::control::Command::Accounts).unwrap();
        assert!(!accounts.to_string().contains("synthetic"));
        assert!(app
            .request(id(&app.data.accounts[0]).into(), Action::Profile)
            .is_err());
        assert!(app.pending.is_empty());
        let key = id(&app.data.accounts[102]).to_owned();
        app.launching.insert(key.clone());
        app.pending
            .push_back((key.clone(), Action::Launch(Join::default()), false));
        app.cancel_launch(&key);
        assert!(app.pending.is_empty());
        app.receive(Event::Reply(Reply {
            id: key,
            login: false,
            quiet: false,
            session: "synthetic".into(),
            value: Ok(Output::Launch(Join::default(), "cancelled".into())),
        }))
        .unwrap();
        assert_eq!(app.sessions.len(), 11);
        let reopened = Store::open(app.data.root.clone()).unwrap();
        assert_eq!(reopened.settings["QuickJoinPlaceId"], 998877);
        unsafe {
            DestroyWindow(w.0);
        }
        fs::remove_dir_all(&app.data.root).unwrap();
    }
}
