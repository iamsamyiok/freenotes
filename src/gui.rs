// ============================================================
// freenotes gui.rs — 纯 Win32 原生 GUI v2(整文件版)
// 单窗口多面板: 顶栏(☰折叠 / ＋新建 / 💾保存 / ⚙设置)
//   + 左侧可折叠边栏(笔记目录) + 右侧主编辑区 + 底部状态栏
// 设置窗: Gitee 令牌 + 上传同步 / 下载同步(分离)
// ============================================================
#![allow(non_snake_case)]
#![allow(clippy::too_many_arguments)]
#![allow(unused_assignments)]

use std::collections::BTreeMap;
use crate::sync::notes_local_dir;
use std::path::PathBuf;

type HWND = isize;
type HFONT = isize;
type LRESULT = isize;
type WPARAM = usize;
type LPARAM = isize;

const WS_OVERLAPPEDWINDOW: u32 = 0x00CF0000;
const WS_CHILD: u32 = 0x40000000;
const WS_VISIBLE: u32 = 0x10000000;
const WS_VSCROLL: u32 = 0x00200000;
const WS_HSCROLL: u32 = 0x00100000;
const WS_BORDER: u32 = 0x00800000;
const ES_MULTILINE: u32 = 0x0004;
const ES_AUTOVSCROLL: u32 = 0x40;
const ES_AUTOHSCROLL: u32 = 0x80;
const ES_PASSWORD: u32 = 0x20;
const WS_EX_CLIENTEDGE: u32 = 0x200;
const LBS_NOTIFY: u32 = 1;
const LBS_HASSTRINGS: u32 = 64;
const SS_LEFT: u32 = 0;
const BS_PUSHBUTTON: u32 = 0;

const WM_CREATE: u32 = 0x0001;
const WM_SIZE: u32 = 0x0005;
const WM_DESTROY: u32 = 0x0002;
const WM_CLOSE: u32 = 0x0010;
const WM_COMMAND: u32 = 0x0111;
const WM_TIMER: u32 = 0x0113;
const WM_SETFONT: u32 = 0x0030;
const WM_APP: u32 = 0x8000;
const WM_SYNC_DONE: u32 = WM_APP + 1;
const WM_GETTEXT: u32 = 0x000D;
const WM_GETTEXTLENGTH: u32 = 0x000E;
const LB_RESETCONTENT: u32 = 0x0184;
const LB_ADDSTRING: u32 = 0x0180;
const LB_GETCOUNT: u32 = 0x018B;
const LB_GETCURSEL: u32 = 0x0188;
const MB_OK: u32 = 0x0;
const MB_ICONWARNING: u32 = 0x30;
const MB_YESNO: u32 = 0x4;
const SW_SHOW: i32 = 5;
const SW_HIDE: i32 = 0;
const CW_USEDEFAULT: i32 = 0x80000000u32 as i32;
const IDYES: i32 = 6;

const ID_SIDEBAR: isize = 104;
const ID_CONTENT: isize = 202;
const ID_STATUS: isize = 105;
const ID_NEW: isize = 103;
const ID_SAVE: isize = 203;
const ID_SETTINGS: isize = 102;
const ID_TOGGLE: isize = 106;
const ID_SB_UPLOAD: isize = 301;
const ID_SB_DOWNLOAD: isize = 302;
const ID_TOKEN: isize = 206;
const ID_SAVETOK: isize = 207;

const CLASS_MAIN: &str = "freenotes_main_wnd";
const CLASS_SET: &str = "freenotes_set_wnd";

const SIDEBAR_W: i32 = 230;
const TOP_H: i32 = 46;
const STATUS_H: i32 = 26;

// ---- Win32 extern(单块集中) ----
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
    fn CreateFontW(h: i32, w: i32, e: i32, o: i32, weight: i32, italic: u32, u: u32, s: u32, charset: u32, o2: u32, c: u32, q: u32, po: u32, face: PCWSTR) -> HFONT;
    fn MoveWindow(h: HWND, x: i32, y: i32, w: i32, h: i32, repaint: i32) -> i32;
    fn IsWindowVisible(h: HWND) -> i32;
    fn InvalidateRect(h: HWND, rect: *mut c_void, erase: i32) -> i32;
    fn SetFocus(h: HWND) -> HWND;
    fn SetTimer(h: HWND, id: usize, ms: u32, proc: *mut c_void) -> usize;
    fn GetClientRect(h: HWND, r: *mut RECT) -> i32;
    fn GetClassNameW(h: HWND, buf: *mut u16, max: i32) -> i32;
    fn DestroyWindow(h: HWND) -> i32;
    fn GetDlgItem(h: HWND, id: isize) -> HWND;
}
#[link(name = "gdi32")]
extern "system" {
    fn DeleteObject(o: isize) -> i32;
    fn CreateSolidBrush(color: u32) -> isize;
    fn GetStockObject(i: i32) -> isize;
    fn SetTextColor(hdc: isize, color: u32) -> i32;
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
#[repr(C)]
struct RECT {
    left: i32, top: i32, right: i32, bottom: i32,
}
type PCWSTR = *const u16;

fn wstr(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

// ---- 颜色 ----
const CLR_BG: u32 = 0x00F8F7F7; // COLORREF 是 0x00BBGGRR
const CLR_TEXT_GRAY: u32 = 0x008E8E8E; // RGB 142,142,142 → COLORREF 8E8E8E
static mut HBR_BG: isize = 0;
static mut HBR_WHITE: isize = 0;

// ---- 应用状态 ----
static mut HMAIN: HWND = 0;
static mut HSET: HWND = 0;
static mut HBTN_TOGGLE: HWND = 0;
static mut HFONT_G: HFONT = 0;
static mut HSIDEBAR: HWND = 0;
static mut HCONTENT: HWND = 0;
static mut HSTATUS: HWND = 0;
static mut SIDEBAR_SHOWN: bool = true;
static mut NOTE_NAMES: Vec<String> = Vec::new();
static mut CURRENT_FILE: String = String::new();
static mut DIRTY: bool = false;
static mut SYNC_RUNNING: bool = false;
static mut LAST_REPORT_S: String = String::new();
static mut MAIN_HWND_STORE: HWND = 0;

unsafe fn relayout() {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    GetClientRect(HMAIN, &mut r);
    let win_w = r.right - r.left;
    let win_h = r.bottom - r.top;
    let sb_visible = IsWindowVisible(HSIDEBAR) != 0;
    let cx = if sb_visible { 10 + SIDEBAR_W + 8 } else { 10 };
    let cw = (win_w - cx - 20).max(200);
    let ch = (win_h - TOP_H - STATUS_H - 26).max(120);
    MoveWindow(HBTN_TOGGLE, 10, 10, 40, 30, 1);
    if sb_visible {
        MoveWindow(HSIDEBAR, 10, TOP_H + 2, SIDEBAR_W, win_h - TOP_H - STATUS_H - 22, 1);
    }
    MoveWindow(HCONTENT, cx, TOP_H + 2, cw, ch, 1);
    MoveWindow(HSTATUS, 10, win_h - STATUS_H - 10, win_w - 20, STATUS_H, 1);
    InvalidateRect(HMAIN, std::ptr::null_mut(), 1);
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

unsafe fn set_font(h: HWND) {
    SendMessageW(h, WM_SETFONT, HFONT_G as WPARAM, 1);
}

unsafe fn reload_sidebar() {
    let names = crate::scan_notes();
    SendMessageW(HSIDEBAR, LB_RESETCONTENT, 0, 0);
    for (name, mtime) in names.iter() {
        let base = name.trim_end_matches(".md");
        let title = match base.split_once('_') {
            Some((_, rest)) => match rest.split_once('_') {
                Some((_, t)) => t.to_string(),
                None => base.to_string(),
            },
            None => base.to_string(),
        };
        SendMessageW(HSIDEBAR, LB_ADDSTRING, 0, wstr(&title).as_ptr() as LPARAM);
    }
    NOTE_NAMES = names.iter().map(|(n, _)| n.clone()).collect();
}

unsafe fn save_current(h: HWND) {
    let len = SendMessageW(HCONTENT, WM_GETTEXTLENGTH, 0, 0) as usize;
    let mut buf = vec![0u16; len + 1];
    SendMessageW(HCONTENT, WM_GETTEXT, (len + 1) as WPARAM, buf.as_mut_ptr() as LPARAM);
    let content = from_wide(&buf);
    if CURRENT_FILE.is_empty() {
        let fname = format!("{}_{}.md", crate::stamp_now(), "笔记");
        std::fs::write(notes_local_dir().join(&fname), &content).ok();
        CURRENT_FILE = fname;
    } else {
        std::fs::write(notes_local_dir().join(&CURRENT_FILE), &content).ok();
    }
    DIRTY = false;
    SetWindowTextW(HSTATUS, wstr(&format!("已保存: {} (设置→上传同步 推送云端)", CURRENT_FILE)).as_ptr());
    reload_sidebar();
}

fn spawn_sync(mode: crate::SyncMode) {
    unsafe {
        if SYNC_RUNNING {
            return;
        }
        SYNC_RUNNING = true;
        let main_hwnd = MAIN_HWND_STORE;
        let token = crate::load_token();
        std::thread::spawn(move || {
            let g = crate::gitee::Gitee::new(token);
            let mut report = Vec::new();
            let r = crate::sync_all(&g, &mut report, mode);
            LAST_REPORT_S = match &r {
                Ok(_) => report.join("; "),
                Err(e) => format!("失败: {}", e),
            };
            SYNC_RUNNING = false;
            PostMessageW(main_hwnd, WM_SYNC_DONE, 0, 0);
        });
    }
}

// ---------------- 主窗口过程 ----------------
unsafe extern "system" fn main_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            MAIN_HWND_STORE = h;
            HBTN_TOGGLE = create_ctl("BUTTON", "\u{2630}", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 10, 10, 40, 30, ID_TOGGLE);
            create_ctl("BUTTON", "＋ 新建", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 56, 10, 88, 30, ID_NEW);
            create_ctl("BUTTON", "💾 保存", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 148, 10, 88, 30, ID_SAVE);
            create_ctl("BUTTON", "⚙ 设置", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 240, 10, 88, 30, ID_SETTINGS);
            HSIDEBAR = create_ctl(
                "LISTBOX", "", LBS_NOTIFY | LBS_HASSTRINGS | WS_CHILD | WS_VISIBLE | WS_VSCROLL,
                0, h, 10, TOP_H + 2, SIDEBAR_W, 520, ID_SIDEBAR,
            );
            HCONTENT = create_ctl(
                "EDIT", "", ES_MULTILINE | ES_AUTOVSCROLL | ES_AUTOHSCROLL | WS_CHILD | WS_VISIBLE | WS_VSCROLL | WS_HSCROLL,
                0, h, 10 + SIDEBAR_W + 8, TOP_H + 2, 620, 520, ID_CONTENT,
            );
            HSTATUS = create_ctl("STATIC", "就绪", SS_LEFT | WS_CHILD | WS_VISIBLE, 0, h, 10, 596, 400, 22, ID_STATUS);
            for id in [ID_SIDEBAR, ID_CONTENT, ID_STATUS, ID_TOGGLE, ID_NEW, ID_SAVE, ID_SETTINGS] {
                set_font(GetDlgItem(h, id));
            }
            reload_sidebar();
            let n = NOTE_NAMES.len();
            SetWindowTextW(HSTATUS, wstr(&format!("共 {} 条笔记 | 双击左侧笔记打开编辑", n)).as_ptr());
            SetTimer(h, 1, 1000, std::ptr::null_mut());
        }
        WM_TIMER => {
            unsafe {
                if !SYNC_RUNNING {
                    let s = LAST_REPORT_S.clone();
                    if !s.is_empty() {
                        SetWindowTextW(HSTATUS, wstr(&format!("{} | 共 {} 条笔记", s, NOTE_NAMES.len())).as_ptr());
                    }
                }
            }
        }
        WM_SIZE => {
            unsafe { relayout() };
        }
        WM_COMMAND => {
            let id = wp as isize & 0xFFFF;
            let notify = (wp >> 16) & 0xFFFF;
            match id {
                ID_TOGGLE => {
                    unsafe {
                        SIDEBAR_SHOWN = !SIDEBAR_SHOWN;
                        ShowWindow(HSIDEBAR, if SIDEBAR_SHOWN { SW_SHOW } else { SW_HIDE });
                        relayout();
                    }
                }
                ID_NEW => {
                    unsafe {
                        if DIRTY {
                            let r = MessageBoxW(h, wstr("当前笔记未保存, 新建将丢弃修改。继续?").as_ptr(), wstr("提示").as_ptr(), MB_ICONWARNING | MB_YESNO);
                            if r != IDYES {
                                return 0;
                            }
                        }
                        CURRENT_FILE.clear();
                        DIRTY = false;
                        SetWindowTextW(HCONTENT, wstr("").as_ptr());
                        SetFocus(HCONTENT);
                        SetWindowTextW(HSTATUS, wstr("新笔记: 输入内容后点 💾 保存").as_ptr());
                    }
                }
                ID_SAVE => {
                    unsafe { save_current(h) };
                }
                ID_SETTINGS => {
                    unsafe { show_settings() };
                }
                ID_SIDEBAR if notify == 2 => unsafe {
                    let sel = SendMessageW(HSIDEBAR, LB_GETCURSEL, 0, 0);
                    if sel >= 0 {
                        let name = NOTE_NAMES.get(sel as usize).cloned().unwrap_or_default();
                        if DIRTY {
                            let r = MessageBoxW(h, wstr("当前笔记有未保存修改, 打开另一篇将丢失。继续?").as_ptr(), wstr("提示").as_ptr(), MB_ICONWARNING | MB_YESNO);
                            if r != IDYES {
                                return 0;
                            }
                        }
                        CURRENT_FILE = name.clone();
                        DIRTY = false;
                        let content = std::fs::read_to_string(notes_local_dir().join(&name)).unwrap_or_default();
                        SetWindowTextW(HCONTENT, wstr(&content).as_ptr());
                        SetWindowTextW(HSTATUS, wstr(&format!("已打开: {} (编辑后点 💾 保存)", name)).as_ptr());
                    }
                },
                _ => {}
            }
        }
        WM_SYNC_DONE => {
            unsafe {
                let report = LAST_REPORT_S.clone();
                reload_sidebar();
                SetWindowTextW(HSTATUS, wstr(&format!("同步完成: {} | 共 {} 条笔记", report, NOTE_NAMES.len())).as_ptr());
            }
        }
        WM_CLOSE => {
            unsafe {
                if DIRTY {
                    let r = MessageBoxW(h, wstr("有未保存修改, 确定退出?").as_ptr(), wstr("提示").as_ptr(), MB_ICONWARNING | MB_YESNO);
                    if r != IDYES {
                        return 0;
                    }
                }
                DestroyWindow(h);
            }
        }
        WM_DESTROY => {
            PostQuitMessage(0);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}

// ---------------- 设置窗口 ----------------
unsafe fn show_settings() {
    if HSET == 0 {
        HSET = CreateWindowExW(
            WS_EX_CLIENTEDGE,
            wstr(CLASS_SET).as_ptr(),
            wstr("设置").as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE,
            240, 160, 440, 290,
            0, 0,
            GetModuleHandleW(std::ptr::null()),
            0,
        );
        ShowWindow(HSET, SW_SHOW);
    } else {
        ShowWindow(HSET, SW_SHOW);
    }
}

// ---------------- 设置窗口过程 ----------------
unsafe extern "system" fn set_wnd_proc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_CREATE => {
            create_ctl("STATIC", "Gitee 私人令牌(与手机 APK 同仓同令牌):", SS_LEFT | WS_CHILD | WS_VISIBLE, 0, h, 14, 14, 400, 20, 900);
            create_ctl("EDIT", "", WS_CHILD | WS_VISIBLE | WS_BORDER | ES_AUTOHSCROLL | ES_PASSWORD, 0, h, 14, 38, 400, 28, ID_TOKEN);
            create_ctl("BUTTON", "保存令牌", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 14, 76, 120, 32, ID_SAVETOK);
            create_ctl("BUTTON", "⬆ 上传同步(本地 → 云端)", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 14, 124, 400, 40, ID_SB_UPLOAD);
            create_ctl("BUTTON", "⬇ 下载同步(云端 → 本地, 含知识库)", BS_PUSHBUTTON | WS_CHILD | WS_VISIBLE, 0, h, 14, 174, 400, 40, ID_SB_DOWNLOAD);
            create_ctl("STATIC", "上传: 把本地新建/修改/删除推到云端。下载: 拉取云端笔记与知识库镜像到本地。", SS_LEFT | WS_CHILD | WS_VISIBLE, 0, h, 14, 226, 410, 36, 901);
            for id in [ID_TOKEN, ID_SAVETOK, ID_SB_UPLOAD, ID_SB_DOWNLOAD, 900, 901] {
                set_font(GetDlgItem(h, id));
            }
            let t = crate::load_token();
            if !t.is_empty() {
                SetWindowTextW(GetDlgItem(h, ID_TOKEN), wstr(&t).as_ptr());
            }
        }
        WM_COMMAND => {
            let id = wp as isize & 0xFFFF;
            match id {
                ID_SAVETOK => {
                    let mut buf = [0u16; 512];
                    GetWindowTextW(GetDlgItem(h, ID_TOKEN), buf.as_mut_ptr(), 512);
                    let t = from_wide(&buf);
                    crate::save_token(t.trim());
                    MessageBoxW(h, wstr("令牌已保存").as_ptr(), wstr("设置").as_ptr(), MB_OK);
                }
                ID_SB_UPLOAD => {
                    if crate::load_token().is_empty() {
                        MessageBoxW(h, wstr("请先保存令牌").as_ptr(), wstr("提示").as_ptr(), MB_ICONWARNING);
                        return 0;
                    }
                    SetWindowTextW(h, wstr("上传同步中…").as_ptr());
                    spawn_sync(crate::SyncMode::Push);
                }
                ID_SB_DOWNLOAD => {
                    if crate::load_token().is_empty() {
                        MessageBoxW(h, wstr("请先保存令牌").as_ptr(), wstr("提示").as_ptr(), MB_ICONWARNING);
                        return 0;
                    }
                    SetWindowTextW(h, wstr("下载同步中…").as_ptr());
                    spawn_sync(crate::SyncMode::Pull);
                }
                _ => {}
            }
        }
        WM_CLOSE => {
            ShowWindow(h, SW_HIDE);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    0
}

// ---------------- 注册与运行 ----------------
pub fn register_and_run() {
    unsafe {
        let hinst = GetModuleHandleW(std::ptr::null());
        for (cls, proc) in [
            (CLASS_MAIN, main_wnd_proc as unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT),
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
                hbrBackground: 17,
                lpszMenuName: std::ptr::null(),
                lpszClassName: wstr(cls).as_ptr(),
            };
            RegisterClassW(&wc);
        }
        HFONT_G = CreateFontW(-15, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 0, 0, wstr("Microsoft YaHei").as_ptr());
        // 窗体底色: 暖白
        HBR_BG = CreateSolidBrush(0x00F8F7F7);
        HBR_WHITE = CreateSolidBrush(0x00FFFFFF);

        HMAIN = CreateWindowExW(
            0,
            wstr(CLASS_MAIN).as_ptr(),
            wstr("个人笔记").as_ptr(),
            WS_OVERLAPPEDWINDOW,
            CW_USEDEFAULT, CW_USEDEFAULT, 1000, 680,
            0, 0, hinst, 0,
        );
        ShowWindow(HMAIN, SW_SHOW);
        UpdateWindow(HMAIN);
        SetTimer(HMAIN, 1, 1000, std::ptr::null_mut());

        let mut msg = MSG { hwnd: 0, message: 0, wParam: 0, lParam: 0, time: 0, pt: (0, 0) };
        while GetMessageW(&mut msg, 0, 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
