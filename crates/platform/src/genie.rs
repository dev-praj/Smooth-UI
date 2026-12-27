//! One-shot screen captures and minimize/restore notifications for the window genie.
use crate::image::Pixels;
use crate::{util, Post};
use std::cell::RefCell;
use std::mem::size_of;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug)]
pub struct Event {
    pub hwnd: isize,
    pub minimized: bool,
    pub destroyed: bool,
    /// Physical desktop pixels.
    pub rect: (i32, i32, i32, i32),
    pub picture: Option<Pixels>,
}

thread_local! {
    static POST: RefCell<Option<Post<Event>>> = const { RefCell::new(None) };
}

/// Copy one visible desktop rectangle. Failure or occlusion is allowed to fall back to normal behavior.
pub fn capture(hwnd: isize, minimized: bool) -> Event {
    let window = util::hwnd(hwnd);
    let foreground = unsafe { GetForegroundWindow() } == window;
    let rect = unsafe {
        if minimized {
            let mut placement = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            if GetWindowPlacement(window, &mut placement).is_err() {
                RECT::default()
            } else if placement.showCmd == SW_SHOWMAXIMIZED.0 as u32 || placement.flags.contains(WPF_RESTORETOMAXIMIZED) {
                let monitor = MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST);
                let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
                if GetMonitorInfoW(monitor, &mut info).as_bool() {
                    info.rcWork
                } else {
                    placement.rcNormalPosition
                }
            } else {
                placement.rcNormalPosition
            }
        } else {
            let mut r = RECT::default();
            let _ = GetWindowRect(window, &mut r);
            r
        }
    };
    let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
    let picture = if !foreground || w <= 0 || h <= 0 || w > 16384 || h > 16384 { None } else { unsafe { pixels(rect, w as u32, h as u32) } };
    Event { hwnd, minimized, destroyed: false, rect: (rect.left, rect.top, rect.right, rect.bottom), picture }
}

unsafe fn pixels(r: RECT, w: u32, h: u32) -> Option<Pixels> {
    let screen = GetDC(None);
    if screen.is_invalid() {
        return None;
    }
    let dc = CreateCompatibleDC(Some(screen));
    if dc.is_invalid() {
        let _ = ReleaseDC(None, screen);
        return None;
    }
    let bitmap = CreateCompatibleBitmap(screen, w as i32, h as i32);
    if bitmap.is_invalid() {
        let _ = DeleteDC(dc);
        let _ = ReleaseDC(None, screen);
        return None;
    }
    let old = SelectObject(dc, bitmap.into());
    let copied = BitBlt(dc, 0, 0, w as i32, h as i32, Some(screen), r.left, r.top, SRCCOPY).is_ok();
    let mut bgra = vec![0u8; w as usize * h as usize * 4];
    let mut info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: w as i32, biHeight: -(h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() },
        ..Default::default()
    };
    let rows = if copied { GetDIBits(dc, bitmap, 0, h, Some(bgra.as_mut_ptr() as _), &mut info, DIB_RGB_COLORS) } else { 0 };
    let _ = SelectObject(dc, old);
    let _ = DeleteObject(bitmap.into());
    let _ = DeleteDC(dc);
    let _ = ReleaseDC(None, screen);
    if rows != h as i32 {
        return None;
    }
    for alpha in bgra.iter_mut().skip(3).step_by(4) {
        *alpha = 255;
    }
    Some(Pixels { w, h, bgra })
}

/// Event callbacks run on a message thread and do work only when a window changes state.
pub fn watch(post: Post<Event>) {
    unsafe extern "system" fn hooked(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, child: i32, _: u32, _: u32) {
        if object != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
            return;
        }
        if event == EVENT_OBJECT_DESTROY {
            POST.with_borrow(|p| {
                if let Some(p) = p {
                    p(Event { hwnd: h.0 as isize, minimized: false, destroyed: true, rect: (0, 0, 0, 0), picture: None })
                }
            });
            return;
        }
        let minimized = match event {
            EVENT_SYSTEM_MINIMIZESTART => true,
            EVENT_SYSTEM_MINIMIZEEND => false,
            _ => return,
        };
        let e = capture(h.0 as isize, minimized);
        POST.with_borrow(|p| {
            if let Some(p) = p {
                p(e)
            }
        });
    }
    util::thread("genie events", move || unsafe {
        POST.set(Some(post));
        let _start = SetWinEventHook(EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZESTART, None, Some(hooked), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        let _end = SetWinEventHook(EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZEEND, None, Some(hooked), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        let _destroy = SetWinEventHook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY, None, Some(hooked), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    });
}
