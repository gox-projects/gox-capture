//! Windows 窗口后端：Win32 FFI（EnumWindows / GetWindowRect / GetWindowText / PID）。
//! 零第三方依赖。进程启动时设置 DPI-Aware，避免缩放下坐标虚拟化。
use crate::model::{MonitorInfo, Rect, ScreenInfo, WindowInfo};
use crate::platform::WindowBackend;

#[repr(C)]
#[derive(Clone, Copy)]
struct RECT { left: i32, top: i32, right: i32, bottom: i32 }

#[link(name = "user32")]
extern "system" {
    fn EnumWindows(lpEnumFunc: Option<extern "system" fn(isize, isize) -> i32>, lParam: isize) -> i32;
    fn IsWindowVisible(hWnd: isize) -> i32;
    fn GetWindowTextLengthW(hWnd: isize) -> i32;
    fn GetWindowTextW(hWnd: isize, lpString: *mut u16, nMaxCount: i32) -> i32;
    fn GetWindowRect(hWnd: isize, lpRect: *mut RECT) -> i32;
    fn GetWindowThreadProcessId(hWnd: isize, lpdwProcessId: *mut u32) -> u32;
    fn GetSystemMetrics(nIndex: i32) -> i32;
    fn SetProcessDPIAware() -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn OpenProcess(dwDesiredAccess: u32, bInheritHandle: i32, dwProcessId: u32) -> isize;
    fn QueryFullProcessImageNameW(hProcess: isize, dwFlags: u32,
                                  lpExeName: *mut u16, lpdwSize: *mut u32) -> i32;
    fn CloseHandle(hObject: isize) -> i32;
}

const SM_XVIRTUALSCREEN: i32 = 76;
const SM_YVIRTUALSCREEN: i32 = 77;
const SM_CXVIRTUALSCREEN: i32 = 78;
const SM_CYVIRTUALSCREEN: i32 = 79;
const SM_CMONITORS: i32 = 80;
const PROCESS_QUERY_LIMITED_INFORMATION: u32 = 0x1000;

pub struct WindowsBackend;

fn ensure_dpi_aware() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| unsafe { SetProcessDPIAware(); });
}

unsafe fn title(hwnd: isize) -> String {
    let len = GetWindowTextLengthW(hwnd);
    if len <= 0 { return String::new(); }
    let mut buf = vec![0u16; (len + 1) as usize];
    GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1);
    String::from_utf16_lossy(&buf[..len as usize])
}

unsafe fn pid_name(pid: u32) -> String {
    if pid == 0 { return String::new(); }
    let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
    if h == 0 { return String::new(); }
    let mut buf = vec![0u16; 32768];
    let mut size = buf.len() as u32;
    let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size);
    CloseHandle(h);
    if ok == 0 { return String::new(); }
    let full = String::from_utf16_lossy(&buf[..size as usize]);
    std::path::Path::new(&full)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default()
}

impl WindowBackend for WindowsBackend {
    fn name(&self) -> &'static str { "win32" }

    fn capabilities(&self) -> serde_json::Value {
        serde_json::json!({"backend": "win32", "available": true, "dpi_aware": true, "gdigrab": true})
    }

    fn list_windows(&self, include_invisible: bool) -> Result<Vec<WindowInfo>, String> {
        ensure_dpi_aware();
        struct Ctx { include_invisible: bool, windows: Vec<WindowInfo> }
        extern "system" fn callback(hwnd: isize, lparam: isize) -> i32 {
            unsafe {
                let ctx = &mut *(lparam as *mut Ctx);
                let visible = IsWindowVisible(hwnd) != 0;
                if !visible && !ctx.include_invisible { return 1; }
                let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
                if GetWindowRect(hwnd, &mut r) == 0 { return 1; }
                let w = r.right - r.left;
                let h = r.bottom - r.top;
                if w <= 0 || h <= 0 { return 1; }
                let mut pid = 0u32;
                GetWindowThreadProcessId(hwnd, &mut pid);
                ctx.windows.push(WindowInfo {
                    id: hwnd.to_string(),
                    title: title(hwnd),
                    rect: Rect::new(r.left, r.top, w, h),
                    pid: if pid > 0 { Some(pid) } else { None },
                    process_name: pid_name(pid),
                    visible,
                    extra: Default::default(),
                });
                1
            }
        }
        let mut ctx = Ctx { include_invisible, windows: Vec::new() };
        unsafe {
            EnumWindows(Some(callback), &mut ctx as *mut Ctx as isize);
        }
        ctx.windows.sort_by(|a, b| {
            (a.pid.unwrap_or(0), &a.title).cmp(&(b.pid.unwrap_or(0), &b.title))
        });
        Ok(ctx.windows)
    }

    fn screen_info(&self) -> Result<ScreenInfo, String> {
        ensure_dpi_aware();
        unsafe {
            let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
            let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
            let w = GetSystemMetrics(SM_CXVIRTUALSCREEN);
            let h = GetSystemMetrics(SM_CYVIRTUALSCREEN);
            let count = GetSystemMetrics(SM_CMONITORS);
            Ok(ScreenInfo {
                width: w as u32, height: h as u32,
                bounds: Rect::new(x, y, w, h),
                monitors: (0..count).map(|i| MonitorInfo {
                    rect: Rect::new(0, 0, 0, 0), name: format!("monitor-{i}"), primary: i == 0,
                }).collect(),
                scale_factor: 1.0,
            })
        }
    }
}
