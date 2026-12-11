// NoteFlow — Tauri 2 入口(含 WebView2 Runtime 检测+缺失自动引导)
#![cfg_attr(all(not(debug_assertions), windows), windows_subsystem = "windows")]

fn wstr(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}
fn from_wide(buf: &[u16]) -> String {
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len])
}

#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(h: isize, text: *const u16, cap: *const u16, kind: u32) -> i32;
}
#[link(name = "advapi32")]
extern "system" {
    fn RegOpenKeyExW(hkey: isize, sub: *const u16, opts: u32, sam: u32, result: *mut isize) -> i32;
    fn RegQueryValueExW(hkey: isize, name: *const u16, res: *mut u32, typ: *mut u32, data: *mut u8, len: *mut u32) -> i32;
    fn RegCloseKey(hkey: isize) -> i32;
}

const HKEY_LOCAL_MACHINE: isize = 0x80000002usize as isize;
const HKEY_CURRENT_USER: isize = 0x80000001usize as isize;
const KEY_READ: u32 = 0x20019;
const MB_OK: u32 = 0x0;
const MB_ICONINFORMATION: u32 = 0x40;

/// 检测 WebView2 Runtime(注册表四位置: HKLM/HKCU × 32/64 位视图)
fn webview2_available() -> bool {
    let paths = [
        "SOFTWARE\\WOW6432Node\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
        "SOFTWARE\\Microsoft\\EdgeUpdate\\Clients\\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}",
    ];
    for root in [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER] {
        for sub in paths.iter() {
            let mut hk: isize = 0;
            let sub_w = wstr(sub);
            unsafe {
                if RegOpenKeyExW(root, sub_w.as_ptr(), 0, KEY_READ, &mut hk) == 0 {
                    let mut buf = [0u16; 64];
                    let mut blen = (buf.len() * 2) as u32;
                    let pv: Vec<u16> = "pv\0".encode_utf16().collect();
                    let st = RegQueryValueExW(hk, pv.as_ptr(), std::ptr::null_mut(), std::ptr::null_mut(), buf.as_mut_ptr() as *mut u8, &mut blen);
                    RegCloseKey(hk);
                    if st == 0 {
                        let ver = from_wide(&buf);
                        if !ver.is_empty() && ver != "0.0.0.0" {
                            return true;
                        }
                    }
                }
            }
        }
    }
    false
}

fn noteflow_lib_run() {
    noteflow_lib::run();
}

fn main() {
    // WebView2 Runtime 检测: 缺失时弹窗提示并自动打开微软官方下载页(双击分发场景关键兜底)
    if !webview2_available() {
        unsafe {
            MessageBoxW(
                0,
                wstr("检测到本机缺少 WebView2 运行时(微软官方组件, 约 5MB)。\n\n点击确定将自动打开微软官网下载安装, 安装完成后重新运行 NoteFlow 即可。").as_ptr(),
                wstr("需要安装 WebView2 运行时").as_ptr(),
                MB_OK | MB_ICONINFORMATION,
            );
        }
        let _ = std::process::Command::new("cmd")
            .args(["/c", "start", "", "https://go.microsoft.com/fwlink/?linkid=2124703"])
            .spawn();
        std::process::exit(0);
    }
    noteflow_lib_run();
}
