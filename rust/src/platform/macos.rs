//! macOS 窗口后端：CoreGraphics FFI（CGWindowListCopyWindowInfo）。
//! 零第三方依赖，手动声明需要的 C 函数与 CF 类型。
use crate::model::{MonitorInfo, Rect, ScreenInfo, WindowInfo};
use crate::platform::WindowBackend;
use std::ffi::{c_char, c_void, CString};

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relativeToWindow: u32) -> *mut c_void;
    fn CGMainDisplayID() -> u32;
}
#[link(name = "CoreFoundation", kind = "framework")]
extern "C" {
    fn CFArrayGetCount(theArray: *mut c_void) -> isize;
    fn CFArrayGetValueAtIndex(theArray: *mut c_void, idx: isize) -> *mut c_void;
    fn CFDictionaryGetValue(theMap: *mut c_void, key: *mut c_void) -> *mut c_void;
    fn CFStringCreateWithCString(alloc: *mut c_void, cstr: *const c_char,
                                 encoding: u32) -> *mut c_void;
    fn CFStringGetCString(theString: *mut c_void, buffer: *mut c_char,
                          bufferSize: isize, encoding: u32) -> i32;
    fn CFNumberGetValue(number: *mut c_void, theType: i32, valuePtr: *mut c_void) -> i32;
    fn CFRelease(cf: *mut c_void);
}

const K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY: u32 = 1 << 0;
const K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;
const K_CG_NULL_WINDOW_ID: u32 = 0;
const K_CF_STRING_ENCODING_UTF8: u32 = 0x08000100;
const K_CF_NUMBER_S_INT32_TYPE: i32 = 3;
const K_CF_NUMBER_DOUBLE_TYPE: i32 = 13;

unsafe fn cfstr(s: &str) -> *mut c_void {
    let c = CString::new(s).unwrap();
    CFStringCreateWithCString(std::ptr::null_mut(), c.as_ptr(), K_CF_STRING_ENCODING_UTF8)
}

unsafe fn dict_str(dict: *mut c_void, key: &str) -> String {
    let k = cfstr(key);
    let v = CFDictionaryGetValue(dict, k);
    CFRelease(k);
    if v.is_null() { return String::new(); }
    let mut buf = [0i8; 4096];
    if CFStringGetCString(v, buf.as_mut_ptr(), buf.len() as isize, K_CF_STRING_ENCODING_UTF8) != 0 {
        std::ffi::CStr::from_ptr(buf.as_ptr()).to_string_lossy().to_string()
    } else { String::new() }
}

unsafe fn dict_num(dict: *mut c_void, key: &str, as_float: bool) -> Option<f64> {
    let k = cfstr(key);
    let v = CFDictionaryGetValue(dict, k);
    CFRelease(k);
    if v.is_null() { return None; }
    if as_float {
        let mut out = 0.0f64;
        if CFNumberGetValue(v, K_CF_NUMBER_DOUBLE_TYPE, &mut out as *mut f64 as *mut c_void) != 0 {
            return Some(out);
        }
    } else {
        let mut out = 0i32;
        if CFNumberGetValue(v, K_CF_NUMBER_S_INT32_TYPE, &mut out as *mut i32 as *mut c_void) != 0 {
            return Some(out as f64);
        }
    }
    None
}

pub struct MacOSBackend;

impl WindowBackend for MacOSBackend {
    fn name(&self) -> &'static str { "coregraphics" }

    fn capabilities(&self) -> serde_json::Value {
        serde_json::json!({"backend": "coregraphics", "available": true, "avfoundation": true, "screencapture": true})
    }

    fn list_windows(&self, include_invisible: bool) -> Result<Vec<WindowInfo>, String> {
        let option = if include_invisible { 0 } else {
            K_CG_WINDOW_LIST_OPTION_ON_SCREEN_ONLY | K_CG_WINDOW_LIST_EXCLUDE_DESKTOP_ELEMENTS
        };
        unsafe {
            let arr = CGWindowListCopyWindowInfo(option, K_CG_NULL_WINDOW_ID);
            if arr.is_null() { return Ok(Vec::new()); }
            let mut windows = Vec::new();
            let count = CFArrayGetCount(arr);
            for i in 0..count {
                let d = CFArrayGetValueAtIndex(arr, i);
                if d.is_null() { continue; }
                let layer = dict_num(d, "kCGWindowLayer", false).unwrap_or(0.0) as i32;
                if layer != 0 { continue; }
                let title = dict_str(d, "kCGWindowName");
                let owner = dict_str(d, "kCGWindowOwnerName");
                if title.is_empty() && owner.is_empty() { continue; }
                let wid = dict_num(d, "kCGWindowNumber", false).unwrap_or(0.0) as u32;
                let pid = dict_num(d, "kCGWindowOwnerPID", false).map(|v| v as u32);
                let bounds = {
                    let k = cfstr("kCGWindowBounds");
                    let b = CFDictionaryGetValue(d, k);
                    CFRelease(k);
                    b
                };
                if bounds.is_null() { continue; }
                let x = dict_num(bounds, "X", true).unwrap_or(0.0) as i32;
                let y = dict_num(bounds, "Y", true).unwrap_or(0.0) as i32;
                let w = dict_num(bounds, "Width", true).unwrap_or(0.0) as i32;
                let h = dict_num(bounds, "Height", true).unwrap_or(0.0) as i32;
                if w <= 0 || h <= 0 { continue; }
                let onscreen = dict_num(d, "kCGWindowIsOnscreen", false);
                windows.push(WindowInfo {
                    id: wid.to_string(),
                    title: if title.is_empty() { owner.clone() } else { title },
                    rect: Rect::new(x, y, w, h), pid,
                    process_name: owner.clone(),
                    visible: onscreen.map(|v| v > 0.0).unwrap_or(true),
                    extra: [("owner".into(), serde_json::json!(owner))].into_iter().collect(),
                });
            }
            CFRelease(arr);
            windows.sort_by(|a, b| {
                (a.pid.unwrap_or(0), &a.title).cmp(&(b.pid.unwrap_or(0), &b.title))
            });
            Ok(windows)
        }
    }

    fn screen_info(&self) -> Result<ScreenInfo, String> {
        // 用系统 screencapture 的 -R 需要逻辑尺寸；这里用 Swift 一次性取主屏 bounds。
        let out = std::process::Command::new("swift")
            .args(["-e", "import AppKit; if let s = NSScreen.main { print(Int(s.frame.width), Int(s.frame.height)) }"])
            .output();
        let (w, h) = if let Ok(o) = out {
            let s = String::from_utf8_lossy(&o.stdout);
            let parts: Vec<&str> = s.split_whitespace().collect();
            if parts.len() >= 2 {
                (parts[0].parse().unwrap_or(1920u32), parts[1].parse().unwrap_or(1080u32))
            } else { (1920, 1080) }
        } else { (1920, 1080) };
        let _ = unsafe { CGMainDisplayID() };
        Ok(ScreenInfo {
            width: w, height: h, bounds: Rect::new(0, 0, w as i32, h as i32),
            monitors: vec![MonitorInfo {
                rect: Rect::new(0, 0, w as i32, h as i32),
                name: "main".into(), primary: true,
            }],
            scale_factor: 1.0,
        })
    }
}
