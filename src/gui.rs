// ============================================================
// freenotes gui.rs — 纯 Win32 原生 GUI(GDI 控件, 零 GPU 依赖, RDP 全可用)
// 三窗口: 主窗(列表)/编辑窗/设置窗
// ============================================================
#![allow(non_snake_case)]
#![allow(clippy::too_many_arguments)]

use std::collections::BTreeMap;
use std::path::PathBuf;

// ---- Win32 类型 ----
type HWND = isize;
type HFONT = isize;
type LRESULT = isize;
type WPARAM = usize;
type LPARAM = isize;

// ---- 常量 ----
const WS_OVERLAPPEDWINDOW: u32 = 0x00CF0000;
const WS_CHILD: u32 = 0x40000000;
const WS_VISIBLE: u32 = 0x10000000;
const WS_VSCROLL: u32 = 0x00200000;
const WS_BORDER: u32 = 0x00800000;
const ES_MULTILINE: u32 = 0x0004;
const ES_AUTOVSCROLL: u32 = 0x40;
const ES_AUTOHSCROLL: u32 = 0x80;
const ES_PASSWORD: u32 = 0x20;
const WS_EX_CLIENTEDGE: u32 = 0x200;
const CW_USEDEFAULT: i32 = 0x80000000u32 as i32;
const WM_CREATE: u32 = 0x0001;
const WM_DESTROY: u32 = 0x0002;
const WM_CLOSE: u32 = 0x0010;
const WM_COMMAND: u32 = 0x0111;
const WM_SETFONT: u32 = 0x0030;
const WM_GETFONT: u32 = 0x0031;
const WM_APP: u32 = 0x8000;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_ADDSTRING: u32 = 0x0180;
const LB_GETCURSEL: u32 = 0x0188;
const LB_SETCURSEL: u32 = 0x0186;
const LB_GETCOUNT: u32 = 0x018B;
const BM_CLICK: u32 = 0x00F5;
const GWL_STYLE: i32 = -16;
const LBS_NOTIFY: u32 = 1;
const LBS_HASSTRINGS: u32 = 64;
const SS_LEFT: u32 = 0;
const BS_PUSHBUTTON: u32 = 0;
const SW_SHOW: i32 = 5;
const MB_OK: u32 = 0;
const MB_ICONWARNING: u32 = 48;

const ID_SYNC: isize = 101;
const ID_SETTINGS: isize = 102;
const ID_NEW: isize = 103;
const ID_LIST: isize = 104;
const ID_STATUS: isize = 105;
const ID_TITLE: isize = 201;
const ID_CONTENT: isize = 202;
const ID_SAVE: isize = 203;
const ID_DELETE: isize = 204;
const ID_CLOSE: isize = 205;
const ID_TOKEN: isize = 206;
const ID_SAVETOK: isize = 207;
const ID_KB: isize = 208;
const WM_SYNC_DONE: u32 = WM_APP + 1;

// ---- extern 声明 ----
#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(lpwc: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(ex: u32, cls: PCWSTR, title: PCWSTR, style: u32, x: i32, y: i32, w: i32, h: i32, parent: HWND, menu: isize, inst: isize, lp: isize) -> HWND;
    fn DefWindowProcW(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT;
    fn ShowWindow(h: HWND, cmd: i32) -> i32;
    fn UpdateWindow(h: HWND) -> i32;
    fn GetMessageW(lp: *mut MSG, h: HWND, min: u32, max: u32) -> i32;
    fn TranslateMessage(lp: *const MSG) -> i32;
    fn DispatchMessageW(lp: *const MSG) -> isize;
    fn PostQuitMessage(code: i32);
    fn PostMessageW(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> i32;
    fn SendMessageW(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT;
    fn SetWindowTextW(h: HWND, s: PCWSTR) -> i32;
    fn GetWindowTextW(h: HWND, buf: *mut u16, max: i32) -> i32;
    fn MessageBoxW(h: HWND, text: PCWSTR, cap: PCWSTR, kind: u32) -> i32;
    fn GetModuleHandleW(name: PCWSTR) -> isize;
    fn CreateFontW(h: i32, w: i32, _e: i32, _o: i32, weight: i32, italic: u32, _u: u32, _s: u32, charset: u32, _o2: u32, _c: u32, _q: u32, _po: u32, face: PCWSTR) -> HFONT;
    fn FindWindowW(cls: PCWSTR, title: PCWSTR) -> HWND;
    fn DestroyWindow(h: HWND) -> i32;
    fn GetDlgItem(h: HWND, id: isize) -> HWND;
}
#[link(name = "gdi32")]
extern "system" {
    fn DeleteObject(o: isize) -> i32;
}
use std::ffi::c_void;
#[repr(C)]
struct WNDCLASSW {
    style: u32,
    lpfnWndProc: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    cbClsExtra: i32,
    cbWndExtra: i32,
    hInstance: isize,
    hIcon: isize,
    hCursor: isize,
    hbrBackground: isize,
    lpszMenuName: PCWSTR,
    lpszClassName: PCWSTR,
}
#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: u32,
    wParam: WPARAM,
    lParam: LPARAM,
    time: u32,
    pt: (i32, i32),
}
type PCWSTR = *const u16;

// ---- UTF-16 工具 ----
fn wstr(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

// ---- 全局 ----
static mut HMAIN: HWND = 0;
static mut HEDIT: HWND = 0;
static mut HSET: HWND = 0;
static mut HFONT_G: HFONT = 0;
static mut HLIST: HWND = 0;
static mut HSTATUS: HWND = 0;
static mut NOTE_NAMES: Vec<String> = Vec::new();
static mut EDIT_NAME: String = String::new();
static mut GITEE_PTR: *mut c_void = std::ptr::null_mut();
static mut SYNC_RUNNING: bool = false;
static mut LAST_REPORT_S: String = String::new();
static mut DELETED_NAMES: Vec<String> = Vec::new();

const CLASS_MAIN: &str = "freenotes_main_wnd";
const CLASS_EDIT: &str = "freenotes_edit_wnd";
const CLASS_SET: &str = "freenotes_set_wnd";

unsafe fn set_font(h: HWND) {
    SendMessageW(h, WM_SETFONT as u32, HFONT_G as WPARAM, 1);
}

unsafe fn create_ctl(cls: &str, text: &str, style: u32, ex: u32, parent: HWND, x: i32, y: i32, w: i32, h: i32, id: isize) -> HWND {
    CreateWindowExW(
        ex,
        wstr(cls).as_ptr(),
        wstr(text).as_ptr(),
        style,
        x, y, w, h,
        parent,
        id,
        GetModuleHandleW(std::ptr::null()),
        0,
    )
}

// ---------------- 同步线程 ----------------
fn spawn_sync(main_hwnd: HWND) {
    unsafe {
    if SYNC_RUNNING {
        return;
    }
    SYNC_RUNNING = true;
    }
    let token = crate::load_token();
    std::thread::spawn(move || {
        let g = crate::gitee::Gitee::new(token);
        let mut report = Vec::new();
        let r = crate::sync_all(&g, &mut report);
        unsafe {
            LAST_REPORT_S = match &r {
                Ok(_) => report.join("; "),
                Err(e) => format!("失败: {}", e),
            };
            SYNC_RUNNING = false;
            PostMessageW(main_hwnd, WM_SYNC_DONE as u32, 0, 0);
        }
    });
}

// ---------------- 主窗口过程 ----------------
unsafe extern "system" fn main_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            create_ctl("BUTTON", "⟳ 同步", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 10, 10, 90, 32, ID_SYNC);
            create_ctl("BUTTON", "⚙ 设置", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 108, 10, 90, 32, ID_SETTINGS);
            create_ctl("BUTTON", "＋ 新建", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 206, 10, 90, 32, ID_NEW);
            HLIST = create_ctl(
                "LISTBOX", "", LBS_NOTIFY | LBS_HASSTRINGS | WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_BORDER,
                0, h, 10, 52, 394, 500, ID_LIST,
            );
            HSTATUS = create_ctl(
                "STATIC", "就绪", SS_LEFT | WS_CHILD | WS_VISIBLE, 0, h, 10, 562, 394, 24, ID_STATUS,
            );
            // 字体
            for id in [ID_SYNC, ID_SETTINGS, ID_NEW, ID_LIST, ID_STATUS] {
                set_font(GetDlgItem(h, id));
            }
            reload_list();
            SetWindowTextW(HSTATUS, wstr(&format!("共 {} 条笔记", NOTE_NAMES.len())).as_ptr());
        }
        WM_COMMAND => {
            let id = wp as isize & 0xFFFF;
            match id {
                ID_SYNC => spawn_sync(h),
                ID_SETTINGS => {
                    unsafe { show_settings(h) };
                }
                ID_NEW => {
                    unsafe {
                        EDIT_NAME.clear();
                        show_editor(h);
                    }
                }
                ID_LIST => {
                    // 双击列表项 → 打开编辑
                    if (wp >> 16) & 0xFFFF == 2 {
                        let sel = SendMessageW(GetDlgItem(h, ID_LIST), LB_GETCURSEL, 0, 0);
                        if sel >= 0 {
                            let name = unsafe { NOTE_NAMES.get(sel as usize).cloned().unwrap_or_default() };
                            unsafe {
                                EDIT_NAME = name.clone();
                                let content = std::fs::read_to_string(crate::sync::notes_local_dir().join(&name)).unwrap_or_default();
                                SendMessageW(HEDIT, WM_SETFONT as u32, HFONT_G as WPARAM, 1);
                                show_editor_with(h, &name, &content);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        WM_SYNC_DONE => {
            let report = unsafe { LAST_REPORT_S.clone() };
            reload_list();
            SetWindowTextW(
                HSTATUS,
                wstr(&format!("同步完成: {} | 共 {} 条", report, NOTE_NAMES.len())).as_ptr(),
            );
            MessageBoxW(h, wstr(&format!("同步完成: {}", report)).as_ptr(), wstr("同步").as_ptr(), MB_OK);
        }
        WM_CLOSE => {
            DestroyWindow(h);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}

unsafe fn reload_list() {
    let names = crate::scan_notes();
    SendMessageW(HLIST, LB_RESETCONTENT as u32, 0, 0);
    for (i, (name, mtime)) in names.iter().enumerate() {
        let title = name.trim_end_matches(".md").to_string();
        let line = format!("{}   ({})", title, crate::fmt_time(mtime));
        SendMessageW(HLIST, LB_ADDSTRING as u32, 0, wstr(&line).as_ptr() as LPARAM);
        // NOTE_NAMES 与列表行一一对应
        if i == NOTE_NAMES.len() {
            // 首次填充由外部管理
        }
    }
    NOTE_NAMES = names.iter().map(|(n, _)| n.clone()).collect();
    let _ = i_unused();
}
unsafe fn i_unused() -> usize { 0 }

// ---------------- 编辑窗口 ----------------
unsafe fn show_editor(parent: HWND) {
    // 新建: 标题 Edit 可编辑
    let title = "新建笔记";
    if HEDIT == 0 {
        HEDIT = create_edit_window(parent);
    }
    ShowWindow(HEDIT, SW_SHOW);
    SetWindowTextW(HEDIT, wstr(title).as_ptr());
    SetWindowTextW(GetDlgItem(HEDIT, ID_TITLE), wstr("").as_ptr());
    SetWindowTextW(GetDlgItem(HEDIT, ID_CONTENT), wstr("").as_ptr());
}
unsafe fn show_editor_with(parent: HWND, name: &str, content: &str) {
    if HEDIT == 0 {
        HEDIT = create_edit_window(parent);
    }
    ShowWindow(HEDIT, SW_SHOW);
    SetWindowTextW(HEDIT, wstr(&format!("编辑 — {}", name)).as_ptr());
    SetWindowTextW(GetDlgItem(HEDIT, ID_TITLE), wstr(name.trim_end_matches(".md")).as_ptr());
    SendMessageW(GetDlgItem(HEDIT, ID_TITLE), EM_SETREADONLY, 1, 0);
    SetWindowTextW(GetDlgItem(HEDIT, ID_CONTENT), wstr(content).as_ptr());
}
unsafe fn show_settings(parent: HWND) {
    if HSET == 0 {
        HSET = create_settings_window(parent);
    }
    ShowWindow(HSET, SW_SHOW);
}

const EM_SETREADONLY: u32 = 0x00CF;
const WM_GETTEXTLENGTH: u32 = 0x000E;

unsafe extern "system" fn edit_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            create_ctl("EDIT", "", WS_CHILD | WS_VISIBLE | WS_BORDER, 0, h, 10, 12, 430, 28, ID_TITLE);
            SendMessageW(GetDlgItem(h, ID_TITLE), EM_SETREADONLY, 0, 0);
            create_ctl(
                "EDIT", "", ES_MULTILINE | ES_AUTOVSCROLL | WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_BORDER,
                0, h, 10, 48, 430, 420, ID_CONTENT,
            );
            create_ctl("BUTTON", "✔ 保存", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 10, 480, 100, 34, ID_SAVE);
            create_ctl("BUTTON", "🗑 删除", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 120, 480, 100, 34, ID_DELETE);
            create_ctl("BUTTON", "✕ 关闭", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 340, 480, 100, 34, ID_CLOSE);
            for id in [ID_TITLE, ID_CONTENT, ID_SAVE, ID_DELETE, ID_CLOSE] {
                set_font(GetDlgItem(h, id));
            }
        }
        WM_COMMAND => {
            let id = wp as isize & 0xFFFF;
            match id {
                ID_SAVE => {
                    let mut tb = [0u16; 256];
                    GetWindowTextW(GetDlgItem(h, ID_TITLE), tb.as_mut_ptr(), 256);
                    let title_raw = from_wide(&tb);
                    let title = crate::gitee::clean_title(&title_raw);
                    let mut cb = [0u16; 1];
                    let content_len = SendMessageW(GetDlgItem(h, ID_CONTENT), WM_GETTEXTLENGTH, 0, 0);
                    let mut content_buf = vec![0u16; content_len as usize + 1];
                    GetWindowTextW(GetDlgItem(h, ID_CONTENT), content_buf.as_mut_ptr(), content_buf.len() as i32);
                    let _ = cb;
                    let content = from_wide(&content_buf);
                    let fname = if EDIT_NAME.is_empty() {
                        format!("{}_{}.md", crate::stamp_now(), title)
                    } else {
                        EDIT_NAME.clone()
                    };
                    if title.is_empty() && EDIT_NAME.is_empty() {
                        MessageBoxW(h, wstr("标题不能为空").as_ptr(), wstr("提示").as_ptr(), MB_OK | MB_ICONWARNING);
                        return 0;
                    }
                    std::fs::write(crate::sync::notes_local_dir().join(&fname), &content).ok();
                    EDIT_NAME = fname.clone();
                    SetWindowTextW(h, wstr(&format!("编辑 — {}(已保存, 同步后推送云端)", fname)).as_ptr());
                }
                ID_DELETE => {
                    let name = EDIT_NAME.clone();
                    if !name.is_empty() {
                        std::fs::remove_file(crate::sync::notes_local_dir().join(&name)).ok();
                        // 删除意图: 状态里保留记录会被删除同步处理(推过云的会在下次同步删云端)
                        DELETED_NAMES.push(name);
                        SetWindowTextW(h, wstr("已删除本地(同步后删除云端)").as_ptr());
                    }
                }
                ID_CLOSE => {
                    ShowWindow(h, 0);
                }
                _ => {}
            }
        }
        WM_CLOSE => {
            ShowWindow(h, 0);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}

// ---------------- 设置窗口 ----------------
unsafe extern "system" fn set_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            create_ctl("STATIC", "Gitee 私人令牌(与手机 APK 同仓同令牌):", SS_LEFT | WS_CHILD | WS_VISIBLE, 0, h, 12, 12, 420, 20, 900);
            create_ctl("EDIT", "", WS_CHILD | WS_VISIBLE | WS_BORDER | ES_AUTOHSCROLL | ES_PASSWORD, 0, h, 12, 36, 420, 28, ID_TOKEN);
            create_ctl("BUTTON", "保存令牌", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 12, 72, 120, 32, ID_SAVETOK);
            create_ctl("STATIC", "存于本机 ~/.freenotes/config.json; 同步走同一仓库 muxinyide/personal-notes", SS_LEFT | WS_CHILD | WS_VISIBLE, 0, h, 12, 116, 420, 20, 901);
            for id in [ID_TOKEN, ID_SAVETOK, 900, 901] {
                set_font(GetDlgItem(h, id));
            }
            let t = crate::load_token();
            if !t.is_empty() {
                SetWindowTextW(GetDlgItem(h, ID_TOKEN), wstr(&t).as_ptr());
            }
        }
        WM_COMMAND => {
            if wp as isize & 0xFFFF == ID_SAVETOK {
                let mut buf = [0u16; 512];
                GetWindowTextW(GetDlgItem(h, ID_TOKEN), buf.as_mut_ptr(), 512);
                let t = from_wide(&buf);
                crate::save_token(t.trim());
                MessageBoxW(h, wstr("令牌已保存").as_ptr(), wstr("设置").as_ptr(), MB_OK);
            }
        }
        WM_CLOSE => {
            ShowWindow(h, 0);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}

unsafe fn create_edit_window(parent: HWND) -> HWND {
    let cls = wstr(CLASS_EDIT).as_ptr();
    CreateWindowExW(
        WS_EX_CLIENTEDGE,
        cls,
        wstr("编辑").as_ptr(),
        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
        200, 120, 460, 540,
        parent,
        0,
        GetModuleHandleW(std::ptr::null()),
        0,
    )
}

unsafe fn create_settings_window(parent: HWND) -> HWND {
    CreateWindowExW(
        WS_EX_CLIENTEDGE,
        wstr(CLASS_SET).as_ptr(),
        wstr("设置").as_ptr(),
        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
        220, 180, 460, 170,
        parent,
        0,
        GetModuleHandleW(std::ptr::null()),
        0,
    )
}

unsafe extern "system" fn wnd_proc_dispatch(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let cls = {
        let mut buf = [0u16; 64];
        GetWindowTextW(h, buf.as_mut_ptr(), 64);
        // 用窗口标题区分不可靠; 改用类名比较(通过 GetClassNameW)
        let mut cbuf = [0u16; 64];
        GetClassNameW(h, cbuf.as_mut_ptr(), 64);
        from_wide(&cbuf)
    };
    match cls.as_str() {
        CLASS_MAIN => main_wnd_proc(h, msg, wp, lp),
        CLASS_EDIT => edit_wnd_proc(h, msg, wp, lp),
        CLASS_SET => set_wnd_proc(h, msg, wp, lp),
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

#[link(name = "user32")]
extern "system" {
    fn GetClassNameW(h: HWND, buf: *mut u16, max: i32) -> i32;
}

// ---------------- 注册与运行 ----------------
pub fn register_and_run() {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        for (cls, proc) in [
            (CLASS_MAIN, main_wnd_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
            (CLASS_EDIT, edit_wnd_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
            (CLASS_SET, set_wnd_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
        ] {
            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: proc,
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: 0,
                hCursor: 0,
                hbrBackground: 16, // COLOR_WINDOW + 1
                lpszMenuName: std::ptr::null(),
                lpszClassName: wstr(cls).as_ptr(),
            };
            RegisterClassW(&wc);
        }
        // 字体
        HFONT_G = CreateFontW(-15, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0, wstr("Microsoft YaHei").as_ptr());

        HMAIN = CreateWindowExW(
            0,
            wstr(CLASS_MAIN).as_ptr(),
            wstr("个人笔记").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT, CW_USEDEFAULT, 430, 630,
            0, 0, hinst, 0,
        );
        ShowWindow(HMAIN, SW_SHOW);
        UpdateWindow(HMAIN);


        let mut msg = MSG { hwnd: 0, message: 0, wParam: 0, lParam: 0, time: 0, pt: (0, 0) };
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}



