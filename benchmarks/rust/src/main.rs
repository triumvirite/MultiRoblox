#![windows_subsystem = "windows"]

use std::{
    cell::RefCell,
    fs,
    mem::zeroed,
    ptr::{null, null_mut},
    time::Instant,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::{LibraryLoader::GetModuleHandleW, Performance::QueryPerformanceCounter},
        UI::WindowsAndMessaging::*,
    },
};

const SEARCH: usize = 10;
const TEAM: usize = 11;
const ACCOUNTS: usize = 12;
const SESSIONS: usize = 13;
const START: usize = 14;
const STOP: usize = 15;
const COUNT: usize = 16;

struct Account {
    name: String,
    team: usize,
}

struct Model {
    accounts: Vec<Account>,
    visible: Vec<usize>,
    sessions: Vec<usize>,
}

impl Model {
    fn sample() -> Self {
        let accounts = (0..500)
            .map(|i| Account {
                name: format!("Player{i:04}"),
                team: i % 20 + 1,
            })
            .collect();
        Self {
            accounts,
            visible: Vec::new(),
            sessions: (0..10).collect(),
        }
    }

    fn filter(&mut self, query: &str, team: usize) {
        self.visible.clear();
        self.visible.extend(
            self.accounts
                .iter()
                .enumerate()
                .filter_map(|(index, account)| {
                    let name = account.name.as_bytes();
                    let matches = query.is_empty()
                        || name
                            .windows(query.len())
                            .any(|s| s.eq_ignore_ascii_case(query.as_bytes()));
                    (matches && (team == 0 || team == account.team)).then_some(index)
                }),
        );
    }

    fn start(&mut self, index: usize) {
        if !self.sessions.contains(&index) {
            self.sessions.push(index);
        }
    }
}

thread_local! {
    static MODEL: RefCell<Model> = RefCell::new(Model::sample());
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

// All controls belong to the single UI thread. SendMessageW copies each string synchronously.
unsafe fn message(window: HWND, id: usize, msg: u32, value: usize, data: isize) -> isize {
    SendDlgItemMessageW(window, id as i32, msg, value, data)
}

unsafe fn list(window: HWND, id: usize, rows: impl Iterator<Item = String>) {
    message(window, id, WM_SETREDRAW, 0, 0);
    message(window, id, LB_RESETCONTENT, 0, 0);
    for row in rows {
        let text = wide(&row);
        assert!(message(window, id, LB_ADDSTRING, 0, text.as_ptr() as isize) >= 0);
    }
    message(window, id, WM_SETREDRAW, 1, 0);
    InvalidateRect(GetDlgItem(window, id as i32), null(), 1);
}

unsafe fn filter(window: HWND, model: &mut Model) {
    let mut buffer = [0u16; 256];
    let len = GetDlgItemTextW(window, SEARCH as i32, buffer.as_mut_ptr(), 256);
    let query = String::from_utf16_lossy(&buffer[..len as usize]);
    let team = message(window, TEAM, CB_GETCURSEL, 0, 0) as usize;
    model.filter(&query, team);
    list(
        window,
        ACCOUNTS,
        model.visible.iter().map(|&index| {
            let a = &model.accounts[index];
            format!("{}       Team {:02}", a.name, a.team)
        }),
    );
    let label = format!("{} of 500 accounts", model.visible.len());
    SetDlgItemTextW(window, COUNT as i32, wide(&label).as_ptr());
}

unsafe fn sessions(window: HWND, model: &Model, state: &str) {
    list(
        window,
        SESSIONS,
        model.sessions.iter().map(|&index| {
            format!(
                "{}      Place {}      {}",
                model.accounts[index].name,
                10000 + index,
                state
            )
        }),
    );
}

unsafe fn build(window: HWND, normal: HFONT, heading: HFONT) {
    let add = |class, id: usize, label: &str, flags, x, y, width, height, font: HFONT| {
        let control = CreateWindowExW(
            0,
            class,
            wide(label).as_ptr(),
            WS_CHILD | WS_VISIBLE | flags,
            x,
            y,
            width,
            height,
            window,
            id as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!control.is_null());
        SendMessageW(control, WM_SETFONT, font as usize, 0);
    };
    let scroll = WS_TABSTOP | WS_BORDER | WS_VSCROLL | LBS_NOTIFY as u32;
    add(
        w!("STATIC"),
        0,
        "MultiRoblox    /    Rust preview",
        0,
        26,
        20,
        810,
        38,
        heading,
    );
    add(
        w!("STATIC"),
        0,
        "Local simulation only. All accounts and sessions are fictional.",
        0,
        27,
        62,
        840,
        27,
        normal,
    );
    add(
        w!("STATIC"),
        0,
        "Search accounts",
        0,
        26,
        108,
        180,
        24,
        normal,
    );
    add(
        w!("EDIT"),
        SEARCH,
        "",
        WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
        26,
        136,
        177,
        28,
        normal,
    );
    add(
        w!("COMBOBOX"),
        TEAM,
        "",
        WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
        213,
        136,
        161,
        340,
        normal,
    );
    add(
        w!("LISTBOX"),
        ACCOUNTS,
        "",
        scroll,
        26,
        177,
        348,
        343,
        normal,
    );
    add(w!("STATIC"), COUNT, "", 0, 26, 523, 348, 27, normal);
    add(
        w!("STATIC"),
        0,
        "Simulated instances",
        0,
        407,
        127,
        500,
        38,
        heading,
    );
    add(
        w!("LISTBOX"),
        SESSIONS,
        "",
        scroll,
        407,
        177,
        545,
        343,
        normal,
    );
    add(
        w!("BUTTON"),
        START,
        "Start selected account",
        WS_TABSTOP,
        26,
        552,
        348,
        35,
        normal,
    );
    add(
        w!("BUTTON"),
        STOP,
        "Stop selected instance",
        WS_TABSTOP,
        407,
        552,
        242,
        35,
        normal,
    );
    for team in 0..=20 {
        let label = if team == 0 {
            "All Accounts".to_owned()
        } else {
            format!("Team {team:02}")
        };
        message(
            window,
            TEAM,
            CB_ADDSTRING,
            0,
            wide(&label).as_ptr() as isize,
        );
    }
    message(window, TEAM, CB_SETCURSEL, 0, 0);
    MODEL.with_borrow_mut(|model| {
        filter(window, model);
        sessions(window, model, "Running");
    });
}

unsafe fn paint(window: HWND) {
    RedrawWindow(window, null(), null_mut(), RDW_UPDATENOW | RDW_ALLCHILDREN);
}

unsafe fn cycle(window: HWND, model: &mut Model) {
    for (query, team, count) in [
        ("Player04", 0, 100),
        ("Player04", 2, 5),
        ("", 2, 25),
        ("", 0, 500),
    ] {
        // The command handler skips nested notifications while this function owns the model.
        if message(window, TEAM, CB_GETCURSEL, 0, 0) == team {
            SetDlgItemTextW(window, SEARCH as i32, wide(query).as_ptr());
        } else {
            message(window, TEAM, CB_SETCURSEL, team as usize, 0);
        }
        filter(window, model);
        paint(window);
        assert_eq!(message(window, ACCOUNTS, LB_GETCOUNT, 0, 0), count);
    }
    for state in ["Launching", "Running"] {
        sessions(window, model, state);
        paint(window);
        assert_eq!(message(window, SESSIONS, LB_GETCOUNT, 0, 0), 10);
    }
}

unsafe extern "system" fn procedure(window: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    match msg {
        WM_COMMAND => {
            let id = wp & 0xffff;
            let code = (wp >> 16) as u32;
            MODEL.with(|cell| {
                let Ok(mut model) = cell.try_borrow_mut() else {
                    return;
                };
                match (id, code) {
                    (SEARCH, EN_CHANGE) | (TEAM, CBN_SELCHANGE) => filter(window, &mut model),
                    (START, BN_CLICKED) | (ACCOUNTS, LBN_DBLCLK) => {
                        let pos = message(window, ACCOUNTS, LB_GETCURSEL, 0, 0) as usize;
                        if let Some(&index) = model.visible.get(pos) {
                            model.start(index);
                            sessions(window, &model, "Running");
                        }
                    }
                    (STOP, BN_CLICKED) | (SESSIONS, LBN_DBLCLK) => {
                        let pos = message(window, SESSIONS, LB_GETCURSEL, 0, 0) as usize;
                        if pos < model.sessions.len() {
                            model.sessions.remove(pos);
                            sessions(window, &model, "Running");
                        }
                    }
                    _ => {}
                }
            });
            0
        }
        WM_TIMER if wp == 1 => {
            KillTimer(window, 1);
            MODEL.with_borrow_mut(|model| {
                cycle(window, model);
                let start = Instant::now();
                for _ in 0..10 {
                    cycle(window, model);
                }
                fs::write("work.txt", start.elapsed().as_micros().to_string()).unwrap();
            });
            DestroyWindow(window);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(window, msg, wp, lp),
    }
}

fn main() {
    let bench = std::env::args().nth(1).as_deref() == Some("--benchmark");
    unsafe {
        let class = WNDCLASSW {
            lpszClassName: w!("MultiRobloxRustPreview"),
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(null()),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_WINDOW + 1) as HBRUSH,
            ..zeroed()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let pos = if bench { -20000 } else { CW_USEDEFAULT };
        let window = CreateWindowExW(
            if bench { WS_EX_TOOLWINDOW } else { 0 },
            class.lpszClassName,
            w!("MultiRoblox | Rust preview"),
            WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            pos,
            pos,
            1000,
            640,
            null_mut(),
            null_mut(),
            class.hInstance,
            null(),
        );
        assert!(!window.is_null());
        let font = |size, weight| {
            CreateFontW(
                size,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                5,
                0,
                w!("Segoe UI"),
            )
        };
        let normal = font(-17, FW_NORMAL as i32);
        let heading = font(-26, FW_SEMIBOLD as i32);
        build(window, normal, heading);
        ShowWindow(window, if bench { SW_SHOWNOACTIVATE } else { SW_SHOW });
        paint(window);
        if bench {
            assert_eq!(message(window, ACCOUNTS, LB_GETCOUNT, 0, 0), 500);
            assert_eq!(message(window, SESSIONS, LB_GETCOUNT, 0, 0), 10);
            let mut ticks = 0;
            QueryPerformanceCounter(&mut ticks);
            fs::write("ready.txt", ticks.to_string()).unwrap();
            assert_ne!(SetTimer(window, 1, 4500, None), 0);
        }
        let mut msg = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if IsDialogMessageW(window, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        DeleteObject(normal);
        DeleteObject(heading);
    }
}

#[test]
fn search_and_sessions() {
    let mut model = Model::sample();
    model.filter("pLaYeR04", 2);
    assert_eq!(model.visible, [401, 421, 441, 461, 481]);
    model.start(401);
    model.start(401);
    assert_eq!(model.sessions.len(), 11);
    model.filter("absent", 0);
    assert!(model.visible.is_empty());
    model.filter("", 0);
    assert_eq!(model.visible.len(), 500);
}

#[test]
fn native_control_notifications() {
    unsafe {
        let class = WNDCLASSW {
            lpszClassName: w!("MultiRobloxRustPreviewTest"),
            lpfnWndProc: Some(procedure),
            hInstance: GetModuleHandleW(null()),
            ..zeroed()
        };
        assert_ne!(RegisterClassW(&class), 0);
        let window = CreateWindowExW(
            0,
            class.lpszClassName,
            w!("Test"),
            WS_OVERLAPPED,
            0,
            0,
            1000,
            640,
            null_mut(),
            null_mut(),
            class.hInstance,
            null(),
        );
        assert!(!window.is_null());
        build(window, null_mut(), null_mut());
        SetDlgItemTextW(window, SEARCH as i32, w!("Player04"));
        assert_eq!(message(window, ACCOUNTS, LB_GETCOUNT, 0, 0), 100);
        message(window, TEAM, CB_SETCURSEL, 2, 0);
        SendMessageW(
            window,
            WM_COMMAND,
            TEAM | ((CBN_SELCHANGE as usize) << 16),
            0,
        );
        assert_eq!(message(window, ACCOUNTS, LB_GETCOUNT, 0, 0), 5);
        message(window, ACCOUNTS, LB_SETCURSEL, 0, 0);
        message(window, START, BM_CLICK, 0, 0);
        message(window, START, BM_CLICK, 0, 0);
        assert_eq!(message(window, SESSIONS, LB_GETCOUNT, 0, 0), 11);
        message(window, SESSIONS, LB_SETCURSEL, 10, 0);
        message(window, STOP, BM_CLICK, 0, 0);
        assert_eq!(message(window, SESSIONS, LB_GETCOUNT, 0, 0), 10);
        DestroyWindow(window);
    }
}
