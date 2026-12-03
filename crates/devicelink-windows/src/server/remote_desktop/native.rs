use std::mem::{size_of, size_of_val};
use std::ptr::null_mut;

use image::codecs::jpeg::JpegEncoder;
use image::ExtendedColorType;
use serde::Serialize;
use windows_sys::Win32::Foundation::{LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EnumDisplayMonitors, GdiFlush,
    GetDC, GetMonitorInfoW, ReleaseDC, SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, CAPTUREBLT, COLORONCOLOR, DIB_RGB_COLORS, HDC, HMONITOR,
    MONITORINFOEXW, SRCCOPY,
};
use windows_sys::Win32::System::StationsAndDesktops::{
    CloseDesktop, GetUserObjectInformationW, OpenInputDesktop, DESKTOP_READOBJECTS, UOI_NAME,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, KEYEVENTF_KEYUP,
    KEYEVENTF_UNICODE, MOUSEEVENTF_ABSOLUTE, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_MOVE, MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_VIRTUALDESK,
    MOUSEEVENTF_WHEEL, MOUSEINPUT, VK_BACK, VK_RETURN,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DrawIconEx, GetCursorInfo, GetIconInfo, GetSystemMetrics, CURSORINFO, CURSOR_SHOWING,
    DI_NORMAL, ICONINFO, MONITORINFOF_PRIMARY, SM_CXCURSOR, SM_CXSCREEN, SM_CXVIRTUALSCREEN,
    SM_CYCURSOR, SM_CYSCREEN, SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
    WHEEL_DELTA,
};

use super::{DesktopInput, DesktopKey, PointerAction, ScrollDirection};

const MAX_FRAME_EDGE: i32 = 1280;
const MAX_TEXT_UNITS: usize = 256;

#[derive(Clone, Debug, Serialize)]
pub(super) struct DesktopDisplay {
    pub index: usize,
    pub name: String,
    pub width: i32,
    pub height: i32,
    pub primary: bool,
}

#[derive(Clone, Copy)]
struct MonitorRect {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
}

struct Monitor {
    name: String,
    rect: MonitorRect,
    primary: bool,
}

pub(super) enum CaptureError {
    DesktopUnavailable,
    FrameUnavailable,
}

pub(super) fn is_input_desktop() -> bool {
    // A locked PC or a secure desktop (e.g. a UAC prompt) ends the session.
    unsafe {
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if desktop.is_null() {
            return false;
        }
        let mut name = [0u16; 64];
        let mut needed = 0;
        let ok = GetUserObjectInformationW(
            desktop,
            UOI_NAME,
            name.as_mut_ptr().cast(),
            size_of_val(&name) as u32,
            &mut needed,
        ) != 0;
        CloseDesktop(desktop);
        ok && name
            .iter()
            .take_while(|&&ch| ch != 0)
            .copied()
            .eq("Default".encode_utf16())
    }
}

pub(super) fn displays() -> Vec<DesktopDisplay> {
    monitors()
        .into_iter()
        .enumerate()
        .map(|(index, monitor)| DesktopDisplay {
            index,
            name: monitor.name,
            width: monitor.rect.width,
            height: monitor.rect.height,
            primary: monitor.primary,
        })
        .collect()
}

pub(super) fn clamp_display(index: usize) -> usize {
    let count = monitors().len();
    index.min(count.saturating_sub(1))
}

fn monitors() -> Vec<Monitor> {
    let mut monitors = Vec::new();
    unsafe {
        EnumDisplayMonitors(
            null_mut(),
            std::ptr::null(),
            Some(collect_monitor),
            &mut monitors as *mut Vec<Monitor> as LPARAM,
        );
    }
    if monitors.is_empty() {
        let width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        let height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        if width > 0 && height > 0 {
            monitors.push(Monitor {
                name: "Primary display".to_string(),
                rect: MonitorRect {
                    left: 0,
                    top: 0,
                    width,
                    height,
                },
                primary: true,
            });
        }
    }
    monitors
}

unsafe extern "system" fn collect_monitor(
    handle: HMONITOR,
    _: HDC,
    _: *mut RECT,
    data: LPARAM,
) -> i32 {
    let monitors = &mut *(data as *mut Vec<Monitor>);
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
    if GetMonitorInfoW(handle, &mut info.monitorInfo) == 0 {
        return 1;
    }
    let name_length = info
        .szDevice
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(info.szDevice.len());
    let name = String::from_utf16_lossy(&info.szDevice[..name_length])
        .trim_start_matches("\\\\.\\")
        .to_string();
    let rect = info.monitorInfo.rcMonitor;
    monitors.push(Monitor {
        name,
        rect: MonitorRect {
            left: rect.left,
            top: rect.top,
            width: rect.right - rect.left,
            height: rect.bottom - rect.top,
        },
        primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
    });
    1
}

pub(super) fn capture_jpeg(display: usize) -> Result<Vec<u8>, CaptureError> {
    if !is_input_desktop() {
        return Err(CaptureError::DesktopUnavailable);
    }
    // The dashboard's winit window sets per-monitor DPI awareness at startup, so
    // monitor rectangles and pointer coordinates are physical pixels.
    let monitors = monitors();
    let monitor = monitors
        .get(display.min(monitors.len().saturating_sub(1)))
        .ok_or(CaptureError::FrameUnavailable)?;
    let source = (monitor.rect.width, monitor.rect.height);
    if source.0 <= 0 || source.1 <= 0 {
        return Err(CaptureError::FrameUnavailable);
    }
    let longest_edge = source.0.max(source.1);
    let scale = f64::from(MAX_FRAME_EDGE.min(longest_edge)) / f64::from(longest_edge);
    let width = (f64::from(source.0) * scale).round().max(1.0) as i32;
    let height = (f64::from(source.1) * scale).round().max(1.0) as i32;

    let screen = unsafe { GetDC(null_mut()) };
    if screen.is_null() {
        return Err(CaptureError::FrameUnavailable);
    }
    let result = unsafe { capture_pixels(screen, monitor.rect, width, height) };
    unsafe { ReleaseDC(null_mut(), screen) };
    let rgb = result.ok_or(CaptureError::FrameUnavailable)?;
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, 70)
        .encode(&rgb, width as u32, height as u32, ExtendedColorType::Rgb8)
        .map_err(|_| CaptureError::FrameUnavailable)?;
    Ok(jpeg)
}

unsafe fn capture_pixels(
    screen: HDC,
    source: MonitorRect,
    width: i32,
    height: i32,
) -> Option<Vec<u8>> {
    let memory = CreateCompatibleDC(screen);
    if memory.is_null() {
        return None;
    }
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down BGRX pixels
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut pixels = null_mut();
    let bitmap = CreateDIBSection(memory, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
    if bitmap.is_null() {
        DeleteDC(memory);
        return None;
    }

    let previous = SelectObject(memory, bitmap);
    let mut result = None;
    if !previous.is_null() && !pixels.is_null() {
        SetStretchBltMode(memory, COLORONCOLOR);
        if StretchBlt(
            memory,
            0,
            0,
            width,
            height,
            screen,
            source.left,
            source.top,
            source.width,
            source.height,
            SRCCOPY | CAPTUREBLT,
        ) != 0
        {
            draw_cursor(memory, source, width, height);
            GdiFlush();
            let pixel_count = width as usize * height as usize;
            let bgrx = std::slice::from_raw_parts(pixels.cast::<u8>(), pixel_count * 4);
            let mut rgb = Vec::with_capacity(pixel_count * 3);
            for pixel in bgrx.chunks_exact(4) {
                rgb.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
            }
            result = Some(rgb);
        }
        SelectObject(memory, previous);
    }
    DeleteDC(memory);
    DeleteObject(bitmap);
    result
}

unsafe fn draw_cursor(memory: HDC, source: MonitorRect, width: i32, height: i32) {
    let mut cursor = CURSORINFO {
        cbSize: size_of::<CURSORINFO>() as u32,
        ..Default::default()
    };
    if GetCursorInfo(&mut cursor) == 0 || cursor.flags & CURSOR_SHOWING == 0 {
        return;
    }
    let position = cursor.ptScreenPos;
    if !(source.left..source.left + source.width).contains(&position.x)
        || !(source.top..source.top + source.height).contains(&position.y)
    {
        return;
    }
    let mut icon = ICONINFO::default();
    if GetIconInfo(cursor.hCursor, &mut icon) == 0 {
        return;
    }
    let scale_x = f64::from(width) / f64::from(source.width);
    let scale_y = f64::from(height) / f64::from(source.height);
    let left = f64::from(position.x - source.left - icon.xHotspot as i32) * scale_x;
    let top = f64::from(position.y - source.top - icon.yHotspot as i32) * scale_y;
    DrawIconEx(
        memory,
        left.round() as i32,
        top.round() as i32,
        cursor.hCursor,
        (f64::from(GetSystemMetrics(SM_CXCURSOR)) * scale_x)
            .round()
            .max(1.0) as i32,
        (f64::from(GetSystemMetrics(SM_CYCURSOR)) * scale_y)
            .round()
            .max(1.0) as i32,
        0,
        null_mut(),
        DI_NORMAL,
    );
    if !icon.hbmColor.is_null() {
        DeleteObject(icon.hbmColor);
    }
    DeleteObject(icon.hbmMask);
}

pub(super) fn apply_input(input: DesktopInput, dragging: &mut bool, display: usize) {
    match input {
        DesktopInput::Pointer { action, x, y } => {
            let monitors = monitors();
            if let Some(monitor) = monitors.get(display.min(monitors.len().saturating_sub(1))) {
                apply_pointer(action, x, y, dragging, monitor.rect);
            }
        }
        DesktopInput::Release if *dragging => *dragging = !release_left(),
        DesktopInput::Release => {}
        DesktopInput::Scroll { direction } => {
            let delta = match direction {
                ScrollDirection::Up => WHEEL_DELTA as i32,
                ScrollDirection::Down => -(WHEEL_DELTA as i32),
            };
            send_input(&[mouse(MOUSEEVENTF_WHEEL, 0, 0, delta as u32)]);
        }
        DesktopInput::Text { text } => type_text(&text),
        DesktopInput::Key { key } => {
            let vk = match key {
                DesktopKey::Enter => VK_RETURN,
                DesktopKey::Backspace => VK_BACK,
            };
            send_input(&[keyboard(vk, 0, 0), keyboard(vk, 0, KEYEVENTF_KEYUP)]);
        }
    }
}

fn apply_pointer(action: PointerAction, x: u16, y: u16, dragging: &mut bool, source: MonitorRect) {
    let (dx, dy) = absolute_point(x, y, source);
    let movement = mouse(
        MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
        dx,
        dy,
        0,
    );
    let left_down = mouse(MOUSEEVENTF_LEFTDOWN, 0, 0, 0);
    let left_up = mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0);
    match action {
        PointerAction::Click if !*dragging => {
            if send_input(&[movement, left_down, left_up]) == 2 {
                *dragging = !release_left();
            }
        }
        PointerAction::RightClick if !*dragging => {
            let right_down = mouse(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0);
            let right_up = mouse(MOUSEEVENTF_RIGHTUP, 0, 0, 0);
            if send_input(&[movement, right_down, right_up]) == 2 {
                send_input(&[right_up]);
            }
        }
        PointerAction::DragStart if !*dragging => {
            *dragging = send_input(&[movement, left_down]) == 2;
        }
        PointerAction::DragMove if *dragging => {
            send_input(&[movement]);
        }
        PointerAction::DragEnd if *dragging => {
            *dragging = send_input(&[movement, left_up]) != 2 && !release_left();
        }
        _ => {}
    }
}

fn absolute_point(x: u16, y: u16, source: MonitorRect) -> (i32, i32) {
    unsafe {
        let virtual_left = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let virtual_top = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let virtual_width = GetSystemMetrics(SM_CXVIRTUALSCREEN).max(2);
        let virtual_height = GetSystemMetrics(SM_CYVIRTUALSCREEN).max(2);
        let source_width = source.width.max(1);
        let source_height = source.height.max(1);
        let screen_x = source.left + (i64::from(x) * i64::from(source_width - 1) / 65_535) as i32;
        let screen_y = source.top + (i64::from(y) * i64::from(source_height - 1) / 65_535) as i32;
        let normalized_x = (i64::from(screen_x - virtual_left) * 65_535
            / i64::from(virtual_width - 1))
        .clamp(0, 65_535) as i32;
        let normalized_y = (i64::from(screen_y - virtual_top) * 65_535
            / i64::from(virtual_height - 1))
        .clamp(0, 65_535) as i32;
        (normalized_x, normalized_y)
    }
}

pub(super) fn release_left() -> bool {
    send_input(&[mouse(MOUSEEVENTF_LEFTUP, 0, 0, 0)]) == 1
}

fn type_text(text: &str) {
    if text.is_empty()
        || text.encode_utf16().count() > MAX_TEXT_UNITS
        || text.chars().any(char::is_control)
    {
        return;
    }
    let mut input = Vec::new();
    for unit in text.encode_utf16() {
        input.push(keyboard(0, unit, KEYEVENTF_UNICODE));
        input.push(keyboard(0, unit, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
    }
    send_input(&input);
}

fn mouse(flags: u32, x: i32, y: i32, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx: x,
                dy: y,
                mouseData: data,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn keyboard(vk: u16, scan: u16, flags: u32) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: scan,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}

fn send_input(input: &[INPUT]) -> u32 {
    unsafe {
        SendInput(
            input.len() as u32,
            input.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    }
}
