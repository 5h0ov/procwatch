//! The console for `pw tui`: raw keyboard and mouse input, the alternate screen, the window's size, and
//! putting everything back the way it was on the way out.
use crate::terminal::{Key, Mouse, MouseKind};
use std::io::Write;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::System::Console::{
    GetConsoleMode, GetConsoleOutputCP, GetConsoleScreenBufferInfo, GetStdHandle, ReadConsoleInputW, SetConsoleMode,
    SetConsoleOutputCP, CONSOLE_MODE, CONSOLE_SCREEN_BUFFER_INFO, ENABLE_ECHO_INPUT, ENABLE_EXTENDED_FLAGS,
    ENABLE_LINE_INPUT, ENABLE_MOUSE_INPUT, ENABLE_PROCESSED_INPUT, ENABLE_QUICK_EDIT_MODE,
    ENABLE_VIRTUAL_TERMINAL_INPUT, ENABLE_VIRTUAL_TERMINAL_PROCESSING, ENABLE_WINDOW_INPUT, INPUT_RECORD, KEY_EVENT,
    LEFT_ALT_PRESSED, LEFT_CTRL_PRESSED, RIGHT_ALT_PRESSED, RIGHT_CTRL_PRESSED, SHIFT_PRESSED, STD_INPUT_HANDLE,
    STD_OUTPUT_HANDLE, WINDOW_BUFFER_SIZE_EVENT,
};
use windows::Win32::System::Console::{
    DOUBLE_CLICK, FROM_LEFT_1ST_BUTTON_PRESSED, MOUSE_EVENT, MOUSE_EVENT_RECORD, MOUSE_WHEELED,
    RIGHTMOST_BUTTON_PRESSED,
};
use windows::Win32::System::Threading::WaitForSingleObject;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    VK_BACK, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE, VK_HOME, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT, VK_TAB,
    VK_UP,
};

/// Alternate screen on, cursor hidden, line wrap off (a full-width row must not scroll the screen).
const ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l\x1b[?7l\x1b[2J";
/// Undoes `ENTER`, and resets colours in case a frame was cut off half-way.
pub const LEAVE: &[u8] = b"\x1b[0m\x1b[?7h\x1b[?25h\x1b[?1049l";

pub struct Guard {
    in_handle: HANDLE,
    out_handle: HANDLE,
    old_in: CONSOLE_MODE,
    old_out: CONSOLE_MODE,
    old_cp: u32,
}

impl Guard {
    pub fn enter() -> anyhow::Result<Self> {
        unsafe {
            let in_handle = GetStdHandle(STD_INPUT_HANDLE)?;
            let out_handle = GetStdHandle(STD_OUTPUT_HANDLE)?;
            let (mut old_in, mut old_out) = (CONSOLE_MODE::default(), CONSOLE_MODE::default());
            // Piped or redirected, there are no keys to read and no screen to draw on.
            if GetConsoleMode(in_handle, &mut old_in).is_err() || GetConsoleMode(out_handle, &mut old_out).is_err() {
                anyhow::bail!("needs an interactive terminal (input or output is redirected)");
            }
            if SetConsoleMode(out_handle, old_out | ENABLE_VIRTUAL_TERMINAL_PROCESSING).is_err() {
                anyhow::bail!("this console doesn't understand escape codes (needs Windows 10 or later)");
            }
            let old_cp = GetConsoleOutputCP();
            // Box drawing and bars are UTF-8.
            let _ = SetConsoleOutputCP(65001);
            // Keys one at a time, no echo; Ctrl+C arrives as a key (not a kill signal) so the
            // screen is always put back; no quick-edit, which freezes output while text is selected.
            // VT input off: arrows come as key codes, not escape sequences to parse. Mouse on, and
            // quick-edit off so clicks reach pw instead of starting a text selection (Shift+drag
            // still selects in Windows Terminal).
            let raw = (old_in | ENABLE_WINDOW_INPUT | ENABLE_EXTENDED_FLAGS | ENABLE_MOUSE_INPUT)
                & !(ENABLE_LINE_INPUT
                    | ENABLE_ECHO_INPUT
                    | ENABLE_PROCESSED_INPUT
                    | ENABLE_QUICK_EDIT_MODE
                    | ENABLE_VIRTUAL_TERMINAL_INPUT);
            let _ = SetConsoleMode(in_handle, raw);
            let mut out = std::io::stdout();
            let _ = out.write_all(ENTER);
            let _ = out.flush();
            Ok(Self { in_handle, out_handle, old_in, old_out, old_cp })
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        let mut out = std::io::stdout();
        let _ = out.write_all(LEAVE);
        let _ = out.flush();
        // Quick-edit is only applied together with the extended-flags bit: without it the user's
        // console would come back unable to select text with the mouse.
        let old_in = if self.old_in & ENABLE_QUICK_EDIT_MODE == ENABLE_QUICK_EDIT_MODE {
            self.old_in | ENABLE_EXTENDED_FLAGS
        } else {
            self.old_in
        };
        unsafe {
            let _ = SetConsoleMode(self.in_handle, old_in);
            let _ = SetConsoleMode(self.out_handle, self.old_out);
            if self.old_cp != 0 {
                let _ = SetConsoleOutputCP(self.old_cp);
            }
        }
    }
}

/// The visible window in columns and rows (not the scroll-back buffer).
pub fn size() -> (u16, u16) {
    unsafe {
        let Ok(h) = GetStdHandle(STD_OUTPUT_HANDLE) else { return (80, 25) };
        let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
        if GetConsoleScreenBufferInfo(h, &mut info).is_err() {
            return (80, 25);
        }
        let cols = (info.srWindow.Right - info.srWindow.Left + 1).max(1) as u16;
        let rows = (info.srWindow.Bottom - info.srWindow.Top + 1).max(1) as u16;
        (cols, rows)
    }
}

/// Waits up to `timeout` for a key press or a resize. Reads one input record at a time, so keys
/// typed quickly (or pasted) all arrive instead of only the first of a batch.
pub fn poll_key(timeout: Duration) -> Option<Key> {
    let deadline = Instant::now() + timeout;
    let h = unsafe { GetStdHandle(STD_INPUT_HANDLE) }.ok()?;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        if unsafe { WaitForSingleObject(h, left.as_millis().min(u32::MAX as u128) as u32) } != WAIT_OBJECT_0 {
            return None;
        }
        let mut rec = [INPUT_RECORD::default()];
        let mut read = 0u32;
        if unsafe { ReadConsoleInputW(h, &mut rec, &mut read) }.is_err() || read == 0 {
            return None;
        }
        // Focus and menu events wake the wait too: skip them and keep waiting.
        if let Some(k) = translate(&rec[0]) {
            return Some(k);
        }
        if Instant::now() >= deadline {
            return None;
        }
    }
}

/// Presses and wheel turns; moves and releases are dropped so they never cost a redraw.
fn mouse(m: MOUSE_EVENT_RECORD) -> Option<Key> {
    let flags = m.dwEventFlags;
    let kind = if flags & MOUSE_WHEELED != 0 {
        // The wheel's turn is the high word of the button state, signed: positive is away from you.
        if (m.dwButtonState >> 16) as u16 as i16 > 0 {
            MouseKind::WheelUp
        } else {
            MouseKind::WheelDown
        }
    } else if flags & DOUBLE_CLICK != 0 && m.dwButtonState & FROM_LEFT_1ST_BUTTON_PRESSED != 0 {
        MouseKind::Double
    } else if flags == 0 && m.dwButtonState & FROM_LEFT_1ST_BUTTON_PRESSED != 0 {
        MouseKind::Left
    } else if flags == 0 && m.dwButtonState & RIGHTMOST_BUTTON_PRESSED != 0 {
        MouseKind::Right
    } else {
        return None;
    };
    // The classic console reports positions in its scroll-back buffer; make them window-relative.
    let (left, top) = unsafe {
        let mut info = CONSOLE_SCREEN_BUFFER_INFO::default();
        match GetStdHandle(STD_OUTPUT_HANDLE) {
            Ok(h) if GetConsoleScreenBufferInfo(h, &mut info).is_ok() => (info.srWindow.Left, info.srWindow.Top),
            _ => (0, 0),
        }
    };
    let p = m.dwMousePosition;
    Some(Key::Mouse(Mouse { x: (p.X - left).max(0) as u16, y: (p.Y - top).max(0) as u16, kind }))
}

fn translate(rec: &INPUT_RECORD) -> Option<Key> {
    let ty = rec.EventType as u32;
    if ty == WINDOW_BUFFER_SIZE_EVENT {
        return Some(Key::Resize);
    }
    if ty == MOUSE_EVENT {
        return mouse(unsafe { rec.Event.MouseEvent });
    }
    if ty != KEY_EVENT {
        return None;
    }
    let k = unsafe { rec.Event.KeyEvent };
    if !k.bKeyDown.as_bool() {
        return None;
    }
    let state = k.dwControlKeyState;
    let ctrl = state & (LEFT_CTRL_PRESSED | RIGHT_CTRL_PRESSED) != 0;
    // AltGr is reported as Ctrl+Alt: AltGr+C on some layouts types a character, not Ctrl+C.
    let alt = state & (LEFT_ALT_PRESSED | RIGHT_ALT_PRESSED) != 0;
    let ch = unsafe { k.uChar.UnicodeChar };
    if ch == 3 || (ctrl && !alt && k.wVirtualKeyCode == u16::from(b'C')) {
        return Some(Key::CtrlC);
    }
    let vk = k.wVirtualKeyCode;
    let ctrl_only = ctrl && !alt;
    let half = ctrl_only || state & SHIFT_PRESSED != 0;
    let key = match vk {
        v if v == VK_UP.0 && ctrl_only => Key::CtrlUp,
        v if v == VK_DOWN.0 && ctrl_only => Key::CtrlDown,
        v if v == VK_UP.0 => Key::Up,
        v if v == VK_DOWN.0 => Key::Down,
        v if v == VK_LEFT.0 => Key::Left,
        v if v == VK_RIGHT.0 => Key::Right,
        v if v == VK_PRIOR.0 && half => Key::HalfPageUp,
        v if v == VK_NEXT.0 && half => Key::HalfPageDown,
        v if v == VK_PRIOR.0 => Key::PageUp,
        v if v == VK_NEXT.0 => Key::PageDown,
        // Ctrl+letter arrives as a control character; report the letter.
        v if ctrl_only && (u16::from(b'A')..=u16::from(b'Z')).contains(&v) => {
            Key::Ctrl(char::from(v as u8).to_ascii_lowercase())
        }
        v if v == VK_HOME.0 => Key::Home,
        v if v == VK_END.0 => Key::End,
        v if v == VK_TAB.0 => {
            if state & SHIFT_PRESSED != 0 {
                Key::BackTab
            } else {
                Key::Tab
            }
        }
        v if v == VK_RETURN.0 => Key::Enter,
        v if v == VK_ESCAPE.0 => Key::Esc,
        v if v == VK_BACK.0 => Key::Backspace,
        v if v == VK_DELETE.0 => Key::Delete,
        _ => match char::from_u32(u32::from(ch)) {
            Some(c) if !c.is_control() && ch != 0 => Key::Char(c),
            _ => return None,
        },
    };
    Some(key)
}
