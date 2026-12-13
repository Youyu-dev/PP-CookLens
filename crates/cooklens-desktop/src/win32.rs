use std::{ffi::c_void, ptr, slice};

use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    Graphics::{
        Dwm::{
            DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
            DWMWCP_ROUND,
        },
        Gdi::{
            BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject,
            EnumDisplayMonitors, GetDC, GetMonitorInfoW, ReleaseDC, SelectObject, BITMAPINFO,
            BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, HMONITOR, MONITORINFO, RGBQUAD, SRCCOPY,
        },
    },
    System::Threading::GetCurrentProcessId,
    UI::WindowsAndMessaging::{
        EnumWindows, GetClientRect, GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW,
        GetWindowThreadProcessId, IsWindowVisible, SetWindowLongPtrW, SetWindowPos, GWL_EXSTYLE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, WS_EX_TRANSPARENT,
    },
};

use cooklens_core::RgbaFrame;

const HWND_TOPMOST: HWND = -1isize as HWND;
const HWND_NOTOPMOST: HWND = -2isize as HWND;
const WS_EX_TOOLWINDOW_VALUE: isize = 0x0000_0080;
const WS_EX_APPWINDOW_VALUE: isize = 0x0004_0000;
const WS_EX_NOACTIVATE_VALUE: isize = 0x0800_0000;
const WM_CLOSE: u32 = 0x0010;
const MONITORINFOF_PRIMARY: u32 = 0x0000_0001;

#[link(name = "user32")]
unsafe extern "system" {
    fn SetProcessDPIAware() -> i32;
    fn ClientToScreen(hwnd: HWND, point: *mut POINT) -> i32;
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> HWND;
    fn PostMessageW(hwnd: HWND, message: u32, wparam: usize, lparam: isize) -> i32;
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl ScreenRect {
    fn contains(&self, other: Self) -> bool {
        other.x >= self.x
            && other.y >= self.y
            && other.x.saturating_add(other.width) <= self.x.saturating_add(self.width)
            && other.y.saturating_add(other.height) <= self.y.saturating_add(self.height)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct VisibleWindow {
    pub hwnd: HWND,
    pub client_rect: ScreenRect,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MonitorInfo {
    pub bounds: ScreenRect,
    pub is_primary: bool,
}

pub fn enable_dpi_awareness() {
    unsafe {
        SetProcessDPIAware();
    }
}

pub fn find_visible_window(
    title_contains: &str,
    display_bounds: Option<ScreenRect>,
    skip_own_process: bool,
) -> Option<VisibleWindow> {
    let mut context = WindowSearch {
        title_contains: title_contains.encode_utf16().collect(),
        display_bounds,
        current_process_id: unsafe { GetCurrentProcessId() },
        skip_own_process,
        found: None,
    };
    unsafe {
        EnumWindows(
            Some(enum_window_callback),
            &mut context as *mut WindowSearch as LPARAM,
        );
    }
    context.found
}

pub fn find_window_by_title(title: &str) -> Option<HWND> {
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let hwnd = unsafe { FindWindowW(ptr::null(), title.as_ptr()) };
    (!hwnd.is_null()).then_some(hwnd)
}

pub fn enumerate_monitors() -> Vec<MonitorInfo> {
    let mut monitors = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            ptr::null_mut(),
            ptr::null(),
            Some(enum_monitor_callback),
            &mut monitors as *mut Vec<MonitorInfo> as LPARAM,
        );
    }
    monitors
}

unsafe extern "system" fn enum_monitor_callback(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    lparam: LPARAM,
) -> i32 {
    let monitors = unsafe { &mut *(lparam as *mut Vec<MonitorInfo>) };
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return 1;
    }
    let rect = info.rcMonitor;
    monitors.push(MonitorInfo {
        bounds: ScreenRect {
            x: rect.left,
            y: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        },
        is_primary: info.dwFlags & MONITORINFOF_PRIMARY != 0,
    });
    1
}

struct WindowSearch {
    title_contains: Vec<u16>,
    display_bounds: Option<ScreenRect>,
    current_process_id: u32,
    skip_own_process: bool,
    found: Option<VisibleWindow>,
}

unsafe extern "system" fn enum_window_callback(hwnd: HWND, lparam: LPARAM) -> i32 {
    let context = unsafe { &mut *(lparam as *mut WindowSearch) };
    if unsafe { IsWindowVisible(hwnd) } == 0 {
        return 1;
    }
    if context.skip_own_process {
        let mut process_id = 0;
        unsafe { GetWindowThreadProcessId(hwnd, &mut process_id) };
        if process_id == context.current_process_id {
            return 1;
        }
    }
    let title_len = unsafe { GetWindowTextLengthW(hwnd) };
    if title_len <= 0 {
        return 1;
    }
    let mut title = vec![0_u16; title_len as usize + 1];
    let copied = unsafe { GetWindowTextW(hwnd, title.as_mut_ptr(), title.len() as i32) };
    if copied <= 0 || !contains_utf16(&title[..copied as usize], &context.title_contains) {
        return 1;
    }
    let Some(client_rect) = client_rect_on_screen(hwnd) else {
        return 1;
    };
    if context
        .display_bounds
        .is_some_and(|display| !display.contains(client_rect))
    {
        return 1;
    }
    context.found = Some(VisibleWindow { hwnd, client_rect });
    0
}

fn contains_utf16(haystack: &[u16], needle: &[u16]) -> bool {
    needle.is_empty()
        || haystack
            .windows(needle.len())
            .any(|window| window == needle)
}

pub fn client_rect_on_screen(hwnd: HWND) -> Option<ScreenRect> {
    let mut rect = RECT::default();
    if unsafe { GetClientRect(hwnd, &mut rect) } == 0 {
        return None;
    }
    let mut origin = POINT { x: 0, y: 0 };
    if unsafe { ClientToScreen(hwnd, &mut origin) } == 0 {
        return None;
    }
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    (width > 0 && height > 0).then_some(ScreenRect {
        x: origin.x,
        y: origin.y,
        width,
        height,
    })
}

pub fn capture_rect(rect: ScreenRect) -> Result<RgbaFrame, String> {
    if rect.width <= 0 || rect.height <= 0 {
        return Err("截屏区域尺寸无效".to_owned());
    }
    let screen_dc = unsafe { GetDC(ptr::null_mut()) };
    if screen_dc.is_null() {
        return Err("无法获取屏幕设备上下文".to_owned());
    }
    let memory_dc = unsafe { CreateCompatibleDC(screen_dc) };
    if memory_dc.is_null() {
        unsafe { ReleaseDC(ptr::null_mut(), screen_dc) };
        return Err("无法创建内存设备上下文".to_owned());
    }

    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader.biSize = std::mem::size_of_val(&info.bmiHeader) as u32;
    info.bmiHeader.biWidth = rect.width;
    info.bmiHeader.biHeight = -rect.height;
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    info.bmiColors[0] = RGBQUAD {
        rgbBlue: 0,
        rgbGreen: 0,
        rgbRed: 0,
        rgbReserved: 0,
    };

    let mut bits: *mut c_void = ptr::null_mut();
    let bitmap: HBITMAP = unsafe {
        CreateDIBSection(
            screen_dc,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            ptr::null_mut(),
            0,
        )
    };
    if bitmap.is_null() || bits.is_null() {
        unsafe {
            DeleteDC(memory_dc);
            ReleaseDC(ptr::null_mut(), screen_dc);
        }
        return Err("无法创建截屏位图".to_owned());
    }
    let previous: HGDIOBJ = unsafe { SelectObject(memory_dc, bitmap as HGDIOBJ) };
    let result = if unsafe {
        BitBlt(
            memory_dc,
            0,
            0,
            rect.width,
            rect.height,
            screen_dc,
            rect.x,
            rect.y,
            SRCCOPY,
        )
    } == 0
    {
        Err("GDI BitBlt 截屏失败".to_owned())
    } else {
        let pixel_count = rect.width as usize * rect.height as usize;
        let bytes = unsafe { slice::from_raw_parts(bits.cast::<u8>(), pixel_count * 4) };
        let (pixels, _) = bytes.as_chunks::<4>();
        let argb = pixels
            .iter()
            .map(|pixel| {
                ((pixel[3] as u32) << 24)
                    | ((pixel[2] as u32) << 16)
                    | ((pixel[1] as u32) << 8)
                    | pixel[0] as u32
            })
            .collect();
        Ok(RgbaFrame::new(
            rect.width as usize,
            rect.height as usize,
            argb,
        ))
    };

    unsafe {
        if !previous.is_null() {
            SelectObject(memory_dc, previous);
        }
        DeleteObject(bitmap as HGDIOBJ);
        DeleteDC(memory_dc);
        ReleaseDC(ptr::null_mut(), screen_dc);
    }
    result
}

pub fn style_overlay(hwnd: HWND) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let updated = (style | WS_EX_TOOLWINDOW_VALUE | WS_EX_NOACTIVATE_VALUE)
            & !(WS_EX_TRANSPARENT as isize);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated);
    }
}

pub fn set_rounded_corners(hwnd: HWND) -> Result<(), i32> {
    let preference = DWMWCP_ROUND;
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            &preference as *const _ as *const c_void,
            std::mem::size_of_val(&preference) as u32,
        )
    };
    if result < 0 {
        Err(result)
    } else {
        Ok(())
    }
}

pub fn set_caption_color(hwnd: HWND, rgb: (u8, u8, u8)) -> Result<(), i32> {
    let color = colorref(rgb);
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_COLOR as u32,
            &color as *const _ as *const c_void,
            std::mem::size_of_val(&color) as u32,
        )
    };
    if result < 0 {
        Err(result)
    } else {
        Ok(())
    }
}

fn colorref((red, green, blue): (u8, u8, u8)) -> u32 {
    u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16)
}

pub fn style_interactive_tool_window(hwnd: HWND) {
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let updated = interactive_tool_window_style(style);
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, updated);
        SetWindowPos(
            hwnd,
            ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER,
        );
    }
}

fn interactive_tool_window_style(style: isize) -> isize {
    (style | WS_EX_TOOLWINDOW_VALUE | WS_EX_NOACTIVATE_VALUE)
        & !(WS_EX_APPWINDOW_VALUE | WS_EX_TRANSPARENT as isize)
}

pub fn move_topmost(hwnd: HWND, x: i32, y: i32) {
    unsafe {
        SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
    }
}

pub fn set_always_on_top(hwnd: HWND, enabled: bool) {
    let insert_after = if enabled {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    unsafe {
        SetWindowPos(
            hwnd,
            insert_after,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
        );
    }
}

pub fn close_window_by_title(title: &str) {
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let hwnd = unsafe { FindWindowW(ptr::null(), title.as_ptr()) };
    if !hwnd.is_null() {
        unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interactive_tool_window_style_excludes_taskbar_and_click_through_flags() {
        let unrelated_style = 0x0000_0004;
        let style = interactive_tool_window_style(
            unrelated_style | WS_EX_APPWINDOW_VALUE | WS_EX_TRANSPARENT as isize,
        );

        assert_eq!(style & WS_EX_TOOLWINDOW_VALUE, WS_EX_TOOLWINDOW_VALUE);
        assert_eq!(style & WS_EX_NOACTIVATE_VALUE, WS_EX_NOACTIVATE_VALUE);
        assert_eq!(style & WS_EX_APPWINDOW_VALUE, 0);
        assert_eq!(style & WS_EX_TRANSPARENT as isize, 0);
        assert_eq!(style & unrelated_style, unrelated_style);
    }

    #[test]
    fn caption_color_uses_windows_colorref_channel_order() {
        assert_eq!(colorref((245, 251, 248)), 0x00F8_FBF5);
    }
}
