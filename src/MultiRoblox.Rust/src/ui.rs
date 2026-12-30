use crate::{theme::Theme, wide};
#[path = "grid.rs"]
mod grid;
pub use grid::edit_grid;
use std::{
    cell::{Cell, RefCell},
    collections::VecDeque,
    mem::zeroed,
    ptr::{null, null_mut},
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
};

pub const SEARCH: i32 = 10;
pub const TEAM: i32 = 11;
pub const ACCOUNTS: i32 = 12;
pub const SESSIONS: i32 = 13;
pub const PLACE: i32 = 14;
pub const JOB: i32 = 15;
pub const QUERY: i32 = 16;
pub const RESULTS: i32 = 17;
pub const STATUS: i32 = 18;
pub const COUNT: i32 = 19;
pub const TAB: i32 = 20;
pub const ADD: i32 = 21;
pub const EDIT: i32 = 22;
pub const REMOVE: i32 = 23;
pub const UP: i32 = 24;
pub const DOWN: i32 = 25;
pub const MORE: i32 = 26;
pub const SETTINGS: i32 = 27;
pub const THEME: i32 = 28;
pub const JOIN: i32 = 29;
pub const QUICK: i32 = 30;
pub const SET_QUICK: i32 = 31;
pub const FAVORITE: i32 = 32;
pub const FETCH: i32 = 33;
pub const LOAD: i32 = 34;
pub const FORGET: i32 = 35;
pub const LEAVE: i32 = 36;
pub const ALL: i32 = 37;
pub const EXIT: i32 = 38;
pub const CLOSE: i32 = 39;
pub const TICK: i32 = 40;
pub const PROFILE: i32 = 41;
pub const BROWSER: i32 = 42;
pub const SIGN_IN: i32 = 43;
pub const CHECK: i32 = 44;
pub const DATA: i32 = 45;
pub const UPDATE: i32 = 46;
pub const UTILITY: i32 = 47;
pub const TRAY: i32 = 48;
pub const WEB_API: i32 = 50;
pub const GRID: i32 = 51;
pub const BACKUP: i32 = 52;
pub const RESTORE: i32 = 53;
pub const IMPORT: i32 = 54;
pub const HISTORY: i32 = 55;
pub const THEMES_DIR: i32 = 56;
pub const CALLBACK: u32 = WM_APP + 1;
pub const WAKE: u32 = WM_APP + 2;
const SS_NOPREFIX: u32 = 128;
const TITLE: i32 = 60;
const INSTANCE_TITLE: i32 = 61;
const LABEL: i32 = 62;
const SUBTITLE: i32 = 63;
const GAMES: i32 = 64;
pub const BELOW: i32 = 65;
const JOB_LABEL: i32 = 66;
const DIALOG_FIELD: i32 = 200;
const DIALOG_LABEL: i32 = 300;

thread_local! {
    static ROWS:RefCell<Vec<String>>=const{RefCell::new(Vec::new())};
    static EVENTS:RefCell<VecDeque<(i32,u32)>>=const{RefCell::new(VecDeque::new())};
    static MODAL:Cell<i32>=const{Cell::new(0)};
    static COLORS:Cell<Theme>=Cell::new(Theme::builtin(false));
    static SILENT:Cell<bool>=const{Cell::new(false)};
    static FONTS:[HFONT;3]=unsafe{[font(-16,400),font(-17,600),font(-25,600)]};
}
unsafe fn font(size: i32, weight: i32) -> HFONT {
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
}
pub fn pop() -> Option<(i32, u32)> {
    EVENTS.with_borrow_mut(|q| q.pop_front())
}
pub fn push(id: i32, code: u32) {
    EVENTS.with_borrow_mut(|q| q.push_back((id, code)))
}
pub fn silent(f: impl FnOnce()) {
    let old = SILENT.replace(true);
    f();
    SILENT.set(old);
}
fn ink(key: &str) -> u32 {
    COLORS.get().color(key)
}

unsafe fn fill(dc: HDC, rect: &RECT, c: u32) {
    SetDCBrushColor(dc, c);
    FillRect(dc, rect, GetStockObject(DC_BRUSH) as HBRUSH);
}
unsafe fn paint(hwnd: HWND, dc: HDC) {
    let mut rect = zeroed();
    GetClientRect(hwnd, &mut rect);
    fill(dc, &rect, ink("BgColor"));
    if !GetDlgItem(hwnd, ACCOUNTS).is_null() {
        fill(
            dc,
            &RECT {
                left: 0,
                top: 74,
                right: 326,
                bottom: rect.bottom - 40,
            },
            ink("SurfaceColor"),
        );
        fill(
            dc,
            &RECT {
                left: 0,
                top: 72,
                right: rect.right,
                bottom: 74,
            },
            ink("AccentColor"),
        );
        fill(
            dc,
            &RECT {
                left: 0,
                top: rect.bottom - 40,
                right: rect.right,
                bottom: rect.bottom,
            },
            ink("SurfaceColor"),
        );
    }
}

unsafe fn draw_button(d: &DRAWITEMSTRUCT) {
    let id = d.CtlID as i32;
    let primary = matches!(id, ADD | JOIN | IDOK | FETCH);
    let danger = matches!(id, REMOVE | ALL);
    let pressed = d.itemState & ODS_SELECTED != 0;
    let bg = if pressed || primary {
        ink("AccentColor")
    } else if danger {
        ink("SurfaceColor")
    } else {
        ink("BorderColor")
    };
    let fg = if primary || pressed {
        ink("AccentTextColor")
    } else if danger {
        ink("DangerColor")
    } else {
        ink("TextColor")
    };
    let dc = d.hDC;
    let mut rect = d.rcItem;
    fill(dc, &rect, bg);
    SetBkMode(dc, TRANSPARENT as i32);
    SetTextColor(dc, fg);
    let old = SelectObject(dc, FONTS.with(|f| f[0]));
    let mut caption = [0u16; 192];
    let len = GetWindowTextW(d.hwndItem, caption.as_mut_ptr(), 192);
    DrawTextW(
        dc,
        caption.as_ptr(),
        len,
        &mut rect,
        DT_VCENTER | DT_CENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
    );
    SelectObject(dc, old);
    if d.itemState & ODS_FOCUS != 0 {
        DrawFocusRect(dc, &rect);
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, wp: usize, lp: isize) -> isize {
    let modal = !GetWindow(hwnd, GW_OWNER).is_null();
    match msg {
        WM_ERASEBKGND => {
            paint(hwnd, wp as HDC);
            1
        }
        WM_CTLCOLORSTATIC | WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => {
            let dc = wp as HDC;
            let id = GetDlgCtrlID(lp as HWND);
            let bg = if msg != WM_CTLCOLORSTATIC {
                ink("Surface2Color")
            } else if matches!(id, STATUS | COUNT) {
                ink("SurfaceColor")
            } else {
                ink("BgColor")
            };
            let fg = if id == SUBTITLE || id == BELOW {
                ink("SubtleTextColor")
            } else {
                ink("TextColor")
            };
            SetTextColor(dc, fg);
            SetBkColor(dc, bg);
            SetDCBrushColor(dc, bg);
            GetStockObject(DC_BRUSH) as isize
        }
        WM_MEASUREITEM if wp as i32 == ACCOUNTS => {
            (*(lp as *mut MEASUREITEMSTRUCT)).itemHeight = 27;
            1
        }
        WM_DRAWITEM if wp as i32 == ACCOUNTS => {
            let d = &*(lp as *const DRAWITEMSTRUCT);
            let selected = d.itemState & ODS_SELECTED != 0;
            let dc = d.hDC;
            let mut r = d.rcItem;
            fill(
                dc,
                &r,
                if selected {
                    ink("AccentColor")
                } else {
                    ink("Surface2Color")
                },
            );
            ROWS.with_borrow(|rows| {
                if let Some(row) = rows.get(d.itemID as usize) {
                    let text = wide(row);
                    r.left += 5;
                    let old = SelectObject(dc, FONTS.with(|f| f[0]));
                    SetBkMode(dc, TRANSPARENT as i32);
                    let ink = if selected {
                        ink("AccentTextColor")
                    } else if row.starts_with(" ▶") || row.starts_with(" ✓") {
                        ink("OkColor")
                    } else if row.starts_with(" ·") {
                        ink("WarnColor")
                    } else if row.starts_with(" !") {
                        ink("DangerColor")
                    } else {
                        ink("TextColor")
                    };
                    SetTextColor(dc, ink);
                    DrawTextW(
                        dc,
                        text.as_ptr(),
                        -1,
                        &mut r,
                        DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
                    );
                    SelectObject(dc, old);
                }
            });
            1
        }
        WM_DRAWITEM if wp != 0 => {
            draw_button(&*(lp as *const DRAWITEMSTRUCT));
            1
        }
        WM_GETMINMAXINFO if !modal => {
            (*(lp as *mut MINMAXINFO)).ptMinTrackSize = POINT { x: 1020, y: 690 };
            0
        }
        WM_SIZE if !modal && wp != SIZE_MINIMIZED as usize => {
            layout(hwnd);
            0
        }
        WM_COMMAND => {
            let id = (wp & 65535) as i32;
            let code = (wp >> 16) as u32;
            if modal {
                if id == IDOK || id == IDCANCEL {
                    MODAL.set(id)
                }
            } else if !SILENT.get()
                && (code == BN_CLICKED
                    || (id == SEARCH && code == EN_CHANGE)
                    || (matches!(id, TEAM | TAB) && code == CBN_SELCHANGE)
                    || (matches!(id, ACCOUNTS | RESULTS | SESSIONS)
                        && matches!(code, LBN_DBLCLK | LBN_SELCHANGE)))
            {
                push(id, code);
            }
            0
        }
        WM_NOTIFY if modal => grid::notify(lp),
        WM_TIMER => {
            push(TICK, 0);
            0
        }
        WM_CLOSE => {
            if modal {
                MODAL.set(IDCANCEL)
            } else {
                push(CLOSE, 0)
            };
            0
        }
        WM_DESTROY if !modal => {
            PostQuitMessage(0);
            0
        }
        CALLBACK => {
            match lp as u32 {
                WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                    ShowWindow(hwnd, SW_RESTORE);
                    SetForegroundWindow(hwnd);
                }
                WM_RBUTTONUP => {
                    let selection = menu(hwnd, &[(TRAY, "Show MultiRoblox"), (EXIT, "Quit")]);
                    if selection != 0 {
                        push(selection, 0)
                    }
                }
                _ => (),
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

unsafe fn app_icon() -> HICON {
    let icon = LoadIconW(GetModuleHandleW(null()), std::ptr::without_provenance(1));
    if icon.is_null() {
        LoadIconW(null_mut(), IDI_APPLICATION)
    } else {
        icon
    }
}

#[derive(Copy, Clone)]
pub struct Window(pub HWND);
impl Window {
    pub fn create(bench: bool) -> Self {
        unsafe {
            let class = WNDCLASSW {
                lpszClassName: w!("MultiRobloxNative"),
                lpfnWndProc: Some(proc),
                hInstance: GetModuleHandleW(null()),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hIcon: app_icon(),
                style: CS_HREDRAW | CS_VREDRAW,
                ..zeroed()
            };
            RegisterClassW(&class);
            let x = if bench {
                -20000
            } else {
                ((GetSystemMetrics(SM_CXSCREEN) - 1100) / 2).max(0)
            };
            let y = if bench {
                -20000
            } else {
                ((GetSystemMetrics(SM_CYSCREEN) - 750) / 2).max(0)
            };
            let hwnd = CreateWindowExW(
                if bench { WS_EX_TOOLWINDOW } else { 0 },
                class.lpszClassName,
                w!("MultiRoblox  •  Rust"),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                x,
                y,
                1100,
                750,
                null_mut(),
                null_mut(),
                class.hInstance,
                null(),
            );
            assert!(!hwnd.is_null());
            let win = Self(hwnd);
            silent(|| {
                for (id, text) in [
                    (TITLE, "MultiRoblox"),
                    (SUBTITLE, "ACCOUNT MANAGER    /    RUST"),
                    (COUNT, "Accounts"),
                    (LABEL, "Place ID or Roblox game link"),
                    (JOB_LABEL, "Job ID (optional)"),
                    (INSTANCE_TITLE, "Running instances"),
                    (GAMES, "Games"),
                    (STATUS, "Ready"),
                    (BELOW, "Select a result to load it or double-click to join."),
                ] {
                    win.add(id, w!("STATIC"), text, SS_NOPREFIX);
                }
                for (id, hint) in [
                    (SEARCH, "Search accounts"),
                    (PLACE, "Place ID or Roblox link"),
                    (JOB, "Job ID (optional)"),
                    (QUERY, "Usernames or IDs"),
                ] {
                    win.add(
                        id,
                        w!("EDIT"),
                        "",
                        WS_TABSTOP | WS_BORDER | ES_AUTOHSCROLL as u32,
                    );
                    win.send(id, EM_SETCUEBANNER, 0, wide(hint).as_ptr() as isize);
                }
                for id in [TEAM, TAB] {
                    win.add(
                        id,
                        w!("COMBOBOX"),
                        "",
                        WS_TABSTOP | WS_VSCROLL | CBS_DROPDOWNLIST as u32,
                    );
                }
                win.combo(
                    TAB,
                    &["Favorites", "Recents", "Servers", "Player finder"],
                    0,
                );
                for id in [ACCOUNTS, SESSIONS, RESULTS] {
                    win.add(
                        id,
                        w!("LISTBOX"),
                        "",
                        WS_TABSTOP
                            | WS_VSCROLL
                            | WS_BORDER
                            | LBS_NOTIFY as u32
                            | LBS_NOINTEGRALHEIGHT as u32
                            | if id == ACCOUNTS {
                                (LBS_EXTENDEDSEL | LBS_NODATA | LBS_OWNERDRAWFIXED) as u32
                            } else {
                                0
                            },
                    );
                }
                for (id, text) in [
                    (ADD, "Add account"),
                    (EDIT, "Edit"),
                    (REMOVE, "Remove"),
                    (UP, "Up"),
                    (DOWN, "Down"),
                    (MORE, "Tools"),
                    (SETTINGS, "Settings"),
                    (THEME, "Theme"),
                    (GRID, "Account grid"),
                    (HISTORY, "History"),
                    (JOIN, "Join"),
                    (QUICK, "Quick join"),
                    (SET_QUICK, "Set quick join"),
                    (FAVORITE, "Favorite"),
                    (FETCH, "Browse"),
                    (LOAD, "Load"),
                    (FORGET, "Remove"),
                    (LEAVE, "Leave"),
                    (ALL, "Close all"),
                    (BROWSER, "Browser"),
                    (CHECK, "Refresh"),
                    (EXIT, "Quit"),
                ] {
                    win.add(id, w!("BUTTON"), text, WS_TABSTOP | BS_OWNERDRAW as u32);
                }
            });
            win.set(
                SUBTITLE,
                &format!("ACCOUNT MANAGER    /    RUST  {}", crate::update::VERSION),
            );
            layout(hwnd);
            win
        }
    }
    unsafe fn add(self, id: i32, class: *const u16, caption: &str, flags: u32) {
        let c = CreateWindowExW(
            0,
            class,
            wide(caption).as_ptr(),
            WS_CHILD | WS_VISIBLE | flags,
            0,
            0,
            1,
            1,
            self.0,
            id as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        assert!(!c.is_null());
        let style = match id {
            TITLE => 2,
            COUNT | LABEL | INSTANCE_TITLE | GAMES => 1,
            _ => 0,
        };
        SendMessageW(c, WM_SETFONT, FONTS.with(|f| f[style] as usize), 0);
    }
    pub fn theme(self, theme: Theme) {
        COLORS.set(theme);
        let dark = theme.dark();
        unsafe {
            let flag = dark as i32;
            DwmSetWindowAttribute(
                self.0,
                DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
                (&flag as *const i32).cast(),
                4,
            );
            RedrawWindow(
                self.0,
                null(),
                null_mut(),
                RDW_ERASE | RDW_INVALIDATE | RDW_ALLCHILDREN,
            );
        }
    }
    pub fn send(self, id: i32, msg: u32, wp: usize, lp: isize) -> isize {
        unsafe { SendDlgItemMessageW(self.0, id, msg, wp, lp) }
    }
    pub fn get(self, id: i32) -> String {
        unsafe {
            let len = GetWindowTextLengthW(GetDlgItem(self.0, id)) + 1;
            let mut s = vec![0u16; len as usize];
            let n = GetDlgItemTextW(self.0, id, s.as_mut_ptr(), len);
            String::from_utf16_lossy(&s[..n as usize])
        }
    }
    pub fn set(self, id: i32, text: &str) {
        unsafe {
            SetDlgItemTextW(self.0, id, wide(text).as_ptr());
        }
    }
    pub fn status(self, text: &str) {
        self.set(STATUS, text)
    }
    pub fn index(self, id: i32) -> usize {
        self.send(id, LB_GETCURSEL, 0, 0) as usize
    }
    pub fn choice(self, id: i32) -> usize {
        self.send(id, CB_GETCURSEL, 0, 0) as usize
    }
    pub fn combo(self, id: i32, entries: &[impl AsRef<str>], selected: usize) {
        self.send(id, CB_RESETCONTENT, 0, 0);
        for entry in entries {
            self.send(id, CB_ADDSTRING, 0, wide(entry.as_ref()).as_ptr() as isize);
        }
        self.send(id, CB_SETCURSEL, selected, 0);
    }
    pub fn update_account(self, pos: usize, text: String) {
        ROWS.with_borrow_mut(|rows| rows[pos] = text);
        unsafe {
            let mut rect: RECT = zeroed();
            if self.send(
                ACCOUNTS,
                LB_GETITEMRECT,
                pos,
                (&mut rect as *mut RECT) as isize,
            ) >= 0
            {
                InvalidateRect(GetDlgItem(self.0, ACCOUNTS), &rect, 0);
            }
        }
    }
    pub fn list(self, id: i32, rows: impl Iterator<Item = String>) {
        self.send(id, WM_SETREDRAW, 0, 0);
        if id == ACCOUNTS {
            let rows: Vec<_> = rows.collect();
            let count = rows.len();
            ROWS.set(rows);
            self.send(id, LB_SETSEL, 0, -1);
            self.send(id, LB_SETCOUNT, count, 0);
            self.send(id, LB_SETTOPINDEX, 0, 0);
        } else {
            self.send(id, LB_RESETCONTENT, 0, 0);
            for row in rows {
                self.send(id, LB_ADDSTRING, 0, wide(&row).as_ptr() as isize);
            }
        }
        self.send(id, WM_SETREDRAW, 1, 0);
        unsafe {
            InvalidateRect(GetDlgItem(self.0, id), null(), 1);
        }
    }
    pub fn info(self, text: &str) {
        unsafe {
            MessageBoxW(self.0, wide(text).as_ptr(), w!("MultiRoblox"), MB_OK);
        }
    }
    pub fn confirm(self, text: &str) -> bool {
        unsafe {
            MessageBoxW(
                self.0,
                wide(text).as_ptr(),
                w!("MultiRoblox"),
                MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
            ) == IDYES
        }
    }
    pub fn tray(self, show: bool) -> bool {
        unsafe {
            let mut data = NOTIFYICONDATAW {
                cbSize: size_of::<NOTIFYICONDATAW>() as u32,
                hWnd: self.0,
                uID: 1,
                uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
                uCallbackMessage: CALLBACK,
                hIcon: app_icon(),
                ..zeroed()
            };
            for (d, c) in data.szTip.iter_mut().zip("MultiRoblox".encode_utf16()) {
                *d = c;
            }
            Shell_NotifyIconW(if show { NIM_ADD } else { NIM_DELETE }, &data) != 0
        }
    }
    pub fn popup(self, items: &[(i32, &str)]) -> i32 {
        unsafe { menu(self.0, items) }
    }

    pub fn file(self, save: bool, json: bool) -> crate::Result<Option<std::path::PathBuf>> {
        use std::os::windows::ffi::OsStringExt;
        use windows_sys::Win32::UI::Controls::Dialogs::*;
        let mut buf = [0u16; 32768];
        if save {
            for (d, c) in buf.iter_mut().zip("MultiRoblox-backup.dat".encode_utf16()) {
                *d = c;
            }
        }
        unsafe {
            let mut ofn = OPENFILENAMEW {
                lStructSize: size_of::<OPENFILENAMEW>() as u32,
                hwndOwner: self.0,
                lpstrFilter: if json {
                    w!("Account metadata (*.json)\0*.json\0")
                } else {
                    w!("Encrypted account backup (*.dat)\0*.dat\0")
                },
                lpstrFile: buf.as_mut_ptr(),
                nMaxFile: buf.len() as u32,
                lpstrDefExt: if json { w!("json") } else { w!("dat") },
                Flags: OFN_NOCHANGEDIR
                    | OFN_PATHMUSTEXIST
                    | OFN_EXPLORER
                    | if save {
                        OFN_OVERWRITEPROMPT
                    } else {
                        OFN_FILEMUSTEXIST
                    },
                ..zeroed()
            };
            let result = if save {
                GetSaveFileNameW(&mut ofn)
            } else {
                GetOpenFileNameW(&mut ofn)
            };
            if result == 0 {
                let err = CommDlgExtendedError();
                return if err == 0 {
                    Ok(None)
                } else {
                    Err(format!("File dialog error {err}"))
                };
            }
            Ok(Some(
                std::ffi::OsString::from_wide(
                    &buf[..buf.iter().position(|v| *v == 0).unwrap_or(buf.len())],
                )
                .into(),
            ))
        }
    }
    pub fn form(self, title: &str, fields: &[(&str, String)]) -> Option<Vec<String>> {
        unsafe {
            let mut rect = zeroed();
            GetWindowRect(self.0, &mut rect);
            let height = fields.len() as i32 * 59 + 105;
            let d = Window(CreateWindowExW(
                WS_EX_DLGMODALFRAME,
                w!("MultiRobloxNative"),
                wide(title).as_ptr(),
                WS_POPUP | WS_CAPTION | WS_SYSMENU,
                rect.left + (rect.right - rect.left - 500) / 2,
                rect.top + (rect.bottom - rect.top - height) / 2,
                500,
                height,
                self.0,
                null_mut(),
                GetModuleHandleW(null()),
                null(),
            ));
            if d.0.is_null() {
                return None;
            }
            for (i, (caption, value)) in fields.iter().enumerate() {
                let i = i as i32;
                d.add(DIALOG_LABEL + i, w!("STATIC"), caption, SS_NOPREFIX);
                position(d.0, DIALOG_LABEL + i, 16, 10 + 59 * i, 450, 22);
                d.add(
                    DIALOG_FIELD + i,
                    w!("EDIT"),
                    value,
                    WS_TABSTOP
                        | WS_BORDER
                        | ES_AUTOHSCROLL as u32
                        | if caption.starts_with("API key") {
                            ES_PASSWORD as u32
                        } else {
                            0
                        },
                );
                position(d.0, DIALOG_FIELD + i, 16, 33 + 59 * i, 454, 28);
            }
            for (id, text, x) in [(IDOK, "OK", 364), (IDCANCEL, "Cancel", 250)] {
                d.add(id, w!("BUTTON"), text, WS_TABSTOP | BS_OWNERDRAW as u32);
                position(d.0, id, x, height - 84, 106, 30);
            }
            MODAL.set(0);
            EnableWindow(self.0, 0);
            ShowWindow(d.0, SW_SHOW);
            SetFocus(GetDlgItem(d.0, DIALOG_FIELD));
            let mut msg = zeroed();
            while MODAL.get() == 0 && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.message == WM_KEYDOWN && msg.wParam == 13 {
                    MODAL.set(IDOK);
                    break;
                }
                if IsDialogMessageW(d.0, &msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            let result = (MODAL.get() == IDOK).then(|| {
                (0..fields.len())
                    .map(|i| d.get(DIALOG_FIELD + i as i32))
                    .collect()
            });
            EnableWindow(self.0, 1);
            DestroyWindow(d.0);
            SetForegroundWindow(self.0);
            result
        }
    }
}

unsafe fn menu(hwnd: HWND, items: &[(i32, &str)]) -> i32 {
    let menu = CreatePopupMenu();
    for (id, text) in items {
        AppendMenuW(
            menu,
            if *id == 0 { MF_SEPARATOR } else { MF_STRING },
            *id as usize,
            wide(text).as_ptr(),
        );
    }
    let mut p = zeroed();
    GetCursorPos(&mut p);
    SetForegroundWindow(hwnd);
    let id = TrackPopupMenu(
        menu,
        TPM_RETURNCMD | TPM_NONOTIFY,
        p.x,
        p.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(menu);
    id
}
unsafe fn position(w: HWND, id: i32, x: i32, y: i32, width: i32, height: i32) {
    MoveWindow(GetDlgItem(w, id), x, y, width, height, 1);
}
unsafe fn layout(w: HWND) {
    if GetDlgItem(w, ACCOUNTS).is_null() {
        return;
    }
    let mut r = zeroed();
    GetClientRect(w, &mut r);
    let (right, bottom) = (r.right - 20, r.bottom);
    let x = 348;
    let width = right - x;
    let split = 320 + (bottom - 462) / 2;
    let at = |id, x, y, width, height| position(w, id, x, y, width, height);
    at(TITLE, 20, 16, 175, 38);
    at(SUBTITLE, 198, 24, 300, 27);
    at(GRID, right - 416, 18, 122, 34);
    at(THEME, right - 284, 18, 88, 34);
    at(SETTINGS, right - 186, 18, 96, 34);
    at(EXIT, right - 80, 18, 80, 34);
    at(COUNT, 18, 90, 288, 25);
    at(SEARCH, 18, 121, 290, 30);
    at(TEAM, 18, 160, 290, 300);
    at(ACCOUNTS, 18, 196, 290, bottom - 368);
    for (i, id) in [UP, DOWN, EDIT, REMOVE].iter().enumerate() {
        at(*id, 18 + i as i32 * 73, bottom - 162, 70, 30);
    }
    at(ADD, 18, bottom - 122, 145, 32);
    at(MORE, 171, bottom - 122, 137, 32);
    at(BROWSER, 18, bottom - 82, 145, 32);
    at(CHECK, 171, bottom - 82, 137, 32);
    at(LABEL, x, 90, width - 326, 25);
    at(JOB_LABEL, right - 316, 90, 206, 25);
    at(PLACE, x, 120, width - 326, 32);
    at(JOB, right - 316, 120, 206, 32);
    at(JOIN, right - 100, 120, 100, 32);
    at(QUICK, x, 162, width - 260, 32);
    at(SET_QUICK, right - 250, 162, 133, 32);
    at(FAVORITE, right - 108, 162, 108, 32);
    at(GAMES, x, 213, width, 25);
    at(TAB, x, 244, 152, 240);
    at(QUERY, x + 162, 244, width - 354, 28);
    at(HISTORY, right - 184, 242, 82, 32);
    at(FETCH, right - 92, 242, 92, 32);
    at(RESULTS, x, 284, width, split - 284);
    at(BELOW, x, split + 12, width - 190, 28);
    at(LOAD, right - 178, split + 7, 80, 31);
    at(FORGET, right - 90, split + 7, 90, 31);
    at(INSTANCE_TITLE, x, split + 58, width - 226, 26);
    at(LEAVE, right - 216, split + 51, 100, 32);
    at(ALL, right - 106, split + 51, 106, 32);
    at(SESSIONS, x, split + 93, width, bottom - split - 148);
    at(STATUS, 18, bottom - 31, right - 18, 25);
}
