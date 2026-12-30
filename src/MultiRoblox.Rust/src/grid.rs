use super::*;
use crate::{
    store::{self, string, Store},
    Result,
};
use serde_json::{json, Value};

const TABLE: i32 = 700;
const HEADERS: [&str; 4] = ["Username", "Alias", "Description", "Categories"];
type Row = [String; 4];
type Sort = Option<(usize, bool)>;

thread_local! {
    static ACTION:Cell<Option<(i32,usize)>>=const{Cell::new(None)};
}

pub(super) unsafe fn notify(lp: isize) -> isize {
    if lp == 0 {
        return 0;
    }
    let hdr = &*(lp as *const NMHDR);
    if hdr.idFrom == TABLE as usize {
        match hdr.code {
            LVN_COLUMNCLICK => {
                let n = &*(lp as *const NMLISTVIEW);
                ACTION.set(Some((-1, n.iSubItem as usize)));
            }
            NM_DBLCLK => {
                let n = &*(lp as *const NMITEMACTIVATE);
                if n.iItem >= 0 {
                    ACTION.set(Some((n.iItem, n.iSubItem as usize)));
                }
            }
            _ => (),
        }
    }
    0
}

fn row(a: &Value) -> Row {
    [
        string(&a["Username"]).into(),
        string(&a["Alias"]).into(),
        string(&a["Note"]).into(),
        a["Categories"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(", "),
    ]
}

fn refresh(w: Window, rows: &[Row], order: &mut [usize], sort: Sort) {
    if let Some((c, descending)) = sort {
        order.sort_by_cached_key(|&i| rows[i][c].to_lowercase());
        if descending {
            order.reverse();
        }
    }
    w.send(TABLE, WM_SETREDRAW, 0, 0);
    w.send(TABLE, LVM_DELETEALLITEMS, 0, 0);
    for (index, &original) in order.iter().enumerate() {
        for (column, text) in rows[original].iter().enumerate() {
            let mut s = wide(text);
            let mut item = LVITEMW {
                mask: LVIF_TEXT,
                iItem: index as i32,
                iSubItem: column as i32,
                pszText: s.as_mut_ptr(),
                ..unsafe { zeroed() }
            };
            w.send(
                TABLE,
                if column == 0 {
                    LVM_INSERTITEMW
                } else {
                    LVM_SETITEMW
                },
                0,
                (&mut item as *mut LVITEMW) as isize,
            );
        }
    }
    w.send(TABLE, WM_SETREDRAW, 1, 0);
    unsafe {
        InvalidateRect(GetDlgItem(w.0, TABLE), null(), 1);
    }
}

fn columns(w: Window, layout: &Value) -> Sort {
    let mut sort = None;
    let mut order = [-1i32; 4];
    for (i, header) in HEADERS.iter().enumerate() {
        let saved = layout
            .as_array()
            .into_iter()
            .flatten()
            .find(|v| v["Header"] == *header)
            .unwrap_or(&Value::Null);
        let width = saved["Width"]
            .as_f64()
            .filter(|v| *v >= 50.)
            .map_or([182, 168, 284, 220][i], |v| v.min(1200.) as i32);
        if let Some(pos) = saved["DisplayIndex"].as_u64().filter(|v| *v < 4) {
            order[pos as usize] = i as i32;
        }
        match string(&saved["SortDirection"]) {
            "Ascending" => sort = Some((i, false)),
            "Descending" => sort = Some((i, true)),
            _ => (),
        }
        let mut text = wide(header);
        let mut col = LVCOLUMNW {
            mask: LVCF_TEXT | LVCF_WIDTH,
            cx: width,
            pszText: text.as_mut_ptr(),
            ..unsafe { zeroed() }
        };
        w.send(
            TABLE,
            LVM_INSERTCOLUMNW,
            i,
            (&mut col as *mut LVCOLUMNW) as isize,
        );
    }
    if !order.contains(&-1) {
        w.send(TABLE, LVM_SETCOLUMNORDERARRAY, 4, order.as_ptr() as isize);
    }
    sort
}

fn layout_state(w: Window, sort: Sort) -> Value {
    let mut order = [0i32, 1, 2, 3];
    w.send(
        TABLE,
        LVM_GETCOLUMNORDERARRAY,
        4,
        order.as_mut_ptr() as isize,
    );
    Value::Array(HEADERS.iter().enumerate().map(|(i,header)|{
        let direction=sort.filter(|(c,_)|*c==i).map(|(_,desc)|if desc{"Descending"}else{"Ascending"});
        json!({"Header":header,"Width":w.send(TABLE,LVM_GETCOLUMNWIDTH,i,0),"DisplayIndex":order.iter().position(|c|*c==i as i32).unwrap_or(i),"SortDirection":direction})
    }).collect())
}

unsafe fn create(parent: Window) -> Result<Window> {
    let init = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_LISTVIEW_CLASSES,
    };
    if InitCommonControlsEx(&init) == 0 {
        return Err("Could not load Windows controls.".into());
    }
    let mut rect = zeroed();
    GetWindowRect(parent.0, &mut rect);
    let w = Window(CreateWindowExW(
        WS_EX_DLGMODALFRAME,
        w!("MultiRobloxNative"),
        w!("Account grid"),
        WS_POPUP | WS_CAPTION | WS_SYSMENU,
        rect.left + (rect.right - rect.left - 944) / 2,
        rect.top + (rect.bottom - rect.top - 580) / 2,
        944,
        580,
        parent.0,
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    ));
    if w.0.is_null() {
        return Err("Could not open grid.".into());
    }
    w.add(
        TABLE,
        WC_LISTVIEWW,
        "",
        WS_TABSTOP | WS_BORDER | LVS_REPORT | LVS_SINGLESEL | LVS_SHOWSELALWAYS,
    );
    position(w.0, TABLE, 16, 16, 896, 454);
    w.send(
        TABLE,
        LVM_SETEXTENDEDLISTVIEWSTYLE,
        0,
        (LVS_EX_FULLROWSELECT | LVS_EX_HEADERDRAGDROP | LVS_EX_DOUBLEBUFFER) as isize,
    );
    w.send(TABLE, LVM_SETBKCOLOR, 0, ink("Surface2Color") as isize);
    w.send(TABLE, LVM_SETTEXTBKCOLOR, 0, ink("Surface2Color") as isize);
    w.send(TABLE, LVM_SETTEXTCOLOR, 0, ink("TextColor") as isize);
    w.add(
        701,
        w!("STATIC"),
        "Double-click a cell to edit. F2 edits a row. Click a heading to sort.",
        SS_NOPREFIX,
    );
    position(w.0, 701, 16, 492, 630, 25);
    for (id, title, x) in [(IDCANCEL, "Cancel", 680), (IDOK, "Save", 804)] {
        w.add(id, w!("BUTTON"), title, WS_TABSTOP | BS_OWNERDRAW as u32);
        position(w.0, id, x, 485, 108, 34);
    }
    Ok(w)
}

// Overlay the selected cell while editing. Keyboard edits and mouse edits share
// the same pending rows and Save/Cancel transaction.
unsafe fn edit_cell(w: Window, index: i32, column: usize, value: &str) -> Option<String> {
    let table = GetDlgItem(w.0, TABLE);
    let mut cell = RECT {
        top: column as i32,
        left: LVIR_BOUNDS as i32,
        ..zeroed()
    };
    if w.send(
        TABLE,
        LVM_GETSUBITEMRECT,
        index as usize,
        (&mut cell as *mut RECT) as isize,
    ) == 0
    {
        return None;
    }
    MapWindowPoints(table, w.0, (&mut cell as *mut RECT).cast(), 2);
    let x = cell.left.clamp(16, 812);
    w.add(
        DIALOG_FIELD,
        w!("EDIT"),
        value,
        WS_BORDER | ES_AUTOHSCROLL as u32,
    );
    let input = GetDlgItem(w.0, DIALOG_FIELD);
    SetWindowPos(
        input,
        HWND_TOP,
        x,
        cell.top,
        (cell.right - x).clamp(100, 912 - x),
        26,
        SWP_SHOWWINDOW,
    );
    SetFocus(input);
    SendMessageW(input, EM_SETSEL, 0, -1);
    let mut msg = zeroed();
    let mut save = true;
    while GetFocus() == input && MODAL.get() == 0 && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
        if msg.message == WM_KEYDOWN && matches!(msg.wParam, 13 | 27 | 9) {
            save = msg.wParam != 27;
            break;
        }
        if msg.message == WM_MOUSEWHEEL {
            break;
        }
        TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let text = save.then(|| w.get(DIALOG_FIELD));
    DestroyWindow(input);
    text
}

pub fn edit_grid(parent: Window, data: &mut Store) -> Result<()> {
    let mut rows: Vec<_> = data.accounts.iter().map(row).collect();
    let mut order: Vec<_> = (0..rows.len()).collect();
    let layout;
    unsafe {
        let w = create(parent)?;
        let mut sort = columns(w, &data.settings["GridLayouts"]["AccountsGrid"]);
        refresh(w, &rows, &mut order, sort);
        ACTION.set(None);
        MODAL.set(0);
        EnableWindow(parent.0, 0);
        ShowWindow(w.0, SW_SHOW);
        SetFocus(GetDlgItem(w.0, TABLE));
        let mut msg = zeroed();
        while MODAL.get() == 0 && GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_KEYDOWN
                && msg.hwnd == GetDlgItem(w.0, TABLE)
                && matches!(msg.wParam, 113 | 13)
            {
                let index = w.send(TABLE, LVM_GETNEXTITEM, usize::MAX, LVNI_SELECTED as isize);
                if index >= 0 {
                    ACTION.set(Some((index as i32, 0)));
                }
            } else if IsDialogMessageW(w.0, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            if let Some((index, c)) = ACTION.take() {
                if index < 0 && c < 4 {
                    sort = Some((c, sort == Some((c, false))));
                    refresh(w, &rows, &mut order, sort);
                } else if let Some(&i) = order.get(index as usize) {
                    let r = &mut rows[i];
                    let changed = if (1..4).contains(&c) {
                        if let Some(new) = edit_cell(w, index, c, &r[c]) {
                            r[c] = new;
                            true
                        } else {
                            false
                        }
                    } else {
                        let fields = w.form(
                            &format!("Edit {}", r[0]),
                            &[
                                ("Alias", r[1].clone()),
                                ("Description", r[2].clone()),
                                ("Categories, separated by commas", r[3].clone()),
                            ],
                        );
                        MODAL.set(0);
                        if let Some(values) = fields {
                            r[1..].clone_from_slice(&values);
                            true
                        } else {
                            false
                        }
                    };
                    if changed {
                        refresh(w, &rows, &mut order, sort);
                        if let Some(pos) = order.iter().position(|v| *v == i) {
                            w.send(TABLE, LVM_ENSUREVISIBLE, pos, 0);
                            let state = LVITEMW {
                                state: LVIS_SELECTED | LVIS_FOCUSED,
                                stateMask: LVIS_SELECTED | LVIS_FOCUSED,
                                ..zeroed()
                            };
                            w.send(
                                TABLE,
                                LVM_SETITEMSTATE,
                                pos,
                                (&state as *const LVITEMW) as isize,
                            );
                        }
                    }
                    SetFocus(GetDlgItem(w.0, TABLE));
                }
            }
        }
        layout = layout_state(w, sort);
        EnableWindow(parent.0, 1);
        DestroyWindow(w.0);
        SetForegroundWindow(parent.0);
        if MODAL.get() != IDOK {
            return Ok(());
        }
    }
    if rows.iter().zip(&data.accounts).any(|(r, a)| r != &row(a)) {
        data.edit_accounts(|accounts| {
            for (a, r) in accounts.iter_mut().zip(rows) {
                if row(a) != r {
                    a["Alias"] = json!(r[1].trim());
                    a["Note"] = json!(r[2]);
                    a["Categories"] = store::groups(&r[3]);
                    a["Group"] = json!("");
                }
            }
        })?;
    }
    if !data.settings["GridLayouts"].is_object() {
        data.settings["GridLayouts"] = json!({});
    }
    data.settings["GridLayouts"]["AccountsGrid"] = layout;
    data.save_settings()
}

#[test]
fn native_grid_layout_and_sort() {
    let parent = Window::create(true);
    unsafe {
        let w = create(parent).unwrap();
        let saved = json!([{"Header":"Alias","Width":202,"SortDirection":"Descending"}]);
        let sort = columns(w, &saved);
        let mut order = [0, 1];
        refresh(
            w,
            &[row(&json!({"Alias":"A"})), row(&json!({"Alias":"B"}))],
            &mut order,
            sort,
        );
        assert_eq!(order, [1, 0]);
        assert_eq!(w.send(TABLE, LVM_GETITEMCOUNT, 0, 0), 2);
        assert_eq!(layout_state(w, sort)[1]["Width"], 202);
        ShowWindow(w.0, SW_SHOWNOACTIVATE);
        PostMessageW(w.0, WM_KEYDOWN, 13, 0);
        assert_eq!(edit_cell(w, 0, 1, "edited").as_deref(), Some("edited"));
        PostMessageW(w.0, WM_KEYDOWN, 27, 0);
        assert!(edit_cell(w, 0, 2, "cancel").is_none());
        DestroyWindow(w.0);
        DestroyWindow(parent.0);
    }
}
