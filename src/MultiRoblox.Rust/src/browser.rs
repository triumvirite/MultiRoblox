use crate::{wide, Result};
use std::{
    cell::RefCell,
    mem::zeroed,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc,
};
use webview2_com::{Microsoft::Web::WebView2::Win32::*, *};
use windows::{
    core::{Interface, HSTRING, PCWSTR, PWSTR},
    Win32::System::WinRT::EventRegistrationToken,
};
use windows_sys::{
    core::w,
    Win32::{
        Foundation::*,
        System::{Com::*, LibraryLoader::GetModuleHandleW},
        UI::WindowsAndMessaging::*,
    },
};

thread_local! {static WEB:RefCell<Option<ICoreWebView2Controller>>=const{RefCell::new(None)};}

unsafe fn resize(hwnd: HWND, c: &ICoreWebView2Controller) {
    let mut rect = zeroed();
    GetClientRect(hwnd, &mut rect);
    let _ = c.SetBounds(windows::Win32::Foundation::RECT {
        left: 0,
        top: 0,
        right: rect.right,
        bottom: rect.bottom,
    });
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: usize, l: isize) -> isize {
    match msg {
        WM_SIZE => {
            WEB.with_borrow(|c| {
                if let Some(c) = c {
                    resize(hwnd, c)
                }
            });
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

// One STA and one app-owned WebView2 profile per window. Login opens a fresh profile.
pub fn open(profile: PathBuf, session: Option<String>, test: bool) -> Result<Option<String>> {
    unsafe {
        if CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32) < 0 {
            return Err("WebView2 could not initialize COM.".into());
        }
        let class = WNDCLASSW {
            lpfnWndProc: Some(proc),
            hInstance: GetModuleHandleW(null()),
            lpszClassName: w!("MultiRobloxWeb"),
            ..zeroed()
        };
        RegisterClassW(&class);
        let hwnd = CreateWindowExW(
            0,
            class.lpszClassName,
            wide(if session.is_some() {
                "Roblox"
            } else {
                "Sign in to Roblox"
            })
            .as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            960,
            740,
            null_mut(),
            null_mut(),
            class.hInstance,
            null(),
        );
        if hwnd.is_null() {
            CoUninitialize();
            return Err("Could not create browser window.".into());
        }
        let result = run(hwnd, &profile, session, test);
        WEB.with_borrow_mut(|c| {
            if let Some(c) = c.take() {
                let _ = c.Close();
            }
        });
        if IsWindow(hwnd) != 0 {
            DestroyWindow(hwnd);
        }
        CoUninitialize();
        result.map_err(|e| format!("WebView2 error: {e}"))
    }
}

unsafe fn run(
    hwnd: HWND,
    profile: &std::path::Path,
    session: Option<String>,
    test: bool,
) -> webview2_com::Result<Option<String>> {
    let folder = HSTRING::from(profile.as_os_str());
    let (tx, rx) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| {
            Ok(CreateCoreWebView2EnvironmentWithOptions(
                PCWSTR::null(),
                &folder,
                None,
                &handler,
            )?)
        }),
        Box::new(move |hr, env| {
            hr?;
            let _ = tx.send(env);
            Ok(())
        }),
    )?;
    let env = rx.recv().ok().flatten().ok_or(Error::TaskCanceled)?;
    let (tx, rx) = mpsc::channel();
    let parent = windows::Win32::Foundation::HWND(hwnd);
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| Ok(env.CreateCoreWebView2Controller(parent, &handler)?)),
        Box::new(move |hr, c| {
            hr?;
            let _ = tx.send(c);
            Ok(())
        }),
    )?;
    let controller = rx.recv().ok().flatten().ok_or(Error::TaskCanceled)?;
    resize(hwnd, &controller);
    WEB.with_borrow_mut(|c| *c = Some(controller.clone()));
    controller.SetIsVisible(true)?;
    let view = controller.CoreWebView2()?;
    view.Settings()?.SetAreDevToolsEnabled(false)?;
    let cookies = view.cast::<ICoreWebView2_2>()?.CookieManager()?;
    let (tx, rx) = mpsc::channel::<String>();
    let mut token = EventRegistrationToken::default();
    if test {
        view.Navigate(&HSTRING::from("about:blank"))?;
        return Ok(None);
    }
    if let Some(value) = session {
        let cookie = cookies.CreateCookie(
            &HSTRING::from(".ROBLOSECURITY"),
            &HSTRING::from(value),
            &HSTRING::from(".roblox.com"),
            &HSTRING::from("/"),
        )?;
        cookie.SetIsSecure(true)?;
        cookie.SetIsHttpOnly(true)?;
        cookies.AddOrUpdateCookie(&cookie)?;
        view.Navigate(&HSTRING::from("https://www.roblox.com/home"))?;
    } else {
        let handler = NavigationCompletedEventHandler::create(Box::new(move |_, _| {
            let tx = tx.clone();
            let done = GetCookiesCompletedHandler::create(Box::new(move |hr, list| {
                hr?;
                if let Some(list) = list {
                    let mut count = 0;
                    list.Count(&mut count)?;
                    for i in 0..count {
                        let cookie = list.GetValueAtIndex(i)?;
                        let mut name = PWSTR::null();
                        cookie.Name(&mut name)?;
                        if take_pwstr(name) == ".ROBLOSECURITY" {
                            let mut value = PWSTR::null();
                            cookie.Value(&mut value)?;
                            let value = take_pwstr(value);
                            if !value.is_empty() {
                                let _ = tx.send(value);
                            }
                        }
                    }
                }
                Ok(())
            }));
            cookies.GetCookies(&HSTRING::from("https://www.roblox.com"), &done)?;
            Ok(())
        }));
        view.add_NavigationCompleted(&handler, &mut token)?;
        view.Navigate(&HSTRING::from("https://www.roblox.com/login"))?;
    }
    ShowWindow(hwnd, SW_SHOW);
    let mut msg = zeroed();
    let mut result = None;
    while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
        if let Ok(value) = rx.try_recv() {
            result = Some(value);
            break;
        }
    }
    let _ = view.remove_NavigationCompleted(token);
    Ok(result)
}

#[test]
#[ignore = "requires the desktop WebView2 runtime"]
fn isolated_webview() {
    let profile = std::env::temp_dir().join(crate::store::guid());
    open(profile.clone(), None, true).unwrap();
    for _ in 0..40 {
        if std::fs::remove_dir_all(&profile).is_ok() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    assert!(!profile.exists());
}
