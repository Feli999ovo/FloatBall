//! Windows 经典 Edit 的结构化选区捕获与精确范围替换（RichEdit 可能丢格式，只识别不替换）。
//!
//! 只走 EM_GETSEL / WM_GETTEXT / EM_SETSEL / EM_REPLACESEL：
//! 不碰剪贴板、不模拟快捷键、不整值重写。macOS 与其他系统暂不启用（明确返回不支持）。

#[cfg(any(windows, test))]
use super::replace::ControlKind;
use super::replace::{
    CapturedSelection, ControlBackend, ControlSnapshot, ExpectedState, ReplaceError, TargetIdentity,
};

#[cfg(any(windows, test))]
const ES_UPPERCASE: isize = 0x0008;
#[cfg(any(windows, test))]
const ES_LOWERCASE: isize = 0x0010;
#[cfg(any(windows, test))]
const ES_PASSWORD: isize = 0x0020;
#[cfg(any(windows, test))]
const ES_OEMCONVERT: isize = 0x0400;
#[cfg(any(windows, test))]
const ES_READONLY: isize = 0x0800;
#[cfg(any(windows, test))]
const ES_NUMBER: isize = 0x2000;
#[cfg(any(windows, test))]
const WS_DISABLED: isize = 0x0800_0000;

#[cfg(any(windows, test))]
pub(crate) fn control_kind(class: &str) -> Option<ControlKind> {
    let lower = class.to_ascii_lowercase();
    if lower == "edit" {
        Some(ControlKind::Edit)
    } else if lower.starts_with("richedit") {
        Some(ControlKind::RichEdit)
    } else {
        None
    }
}

#[cfg(any(windows, test))]
pub(crate) fn style_rejection(style: isize) -> Option<ReplaceError> {
    if style & ES_PASSWORD != 0 {
        Some(ReplaceError::PasswordProtected)
    } else if style & ES_READONLY != 0 {
        Some(ReplaceError::ReadOnly)
    } else if style & WS_DISABLED != 0 {
        Some(ReplaceError::TargetUnavailable)
    } else if style & (ES_NUMBER | ES_UPPERCASE | ES_LOWERCASE | ES_OEMCONVERT) != 0 {
        // 数字/强制大小写/OEM 转换等样式可能改写实际写入内容，无法保证替换结果时不碰。
        Some(ReplaceError::Unsupported)
    } else {
        None
    }
}

pub(crate) struct WinEditBackend;

impl WinEditBackend {
    pub(crate) fn new() -> Self {
        Self
    }
}

impl Default for WinEditBackend {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(windows)]
mod win {
    use super::super::replace::{
        verify_expected, CapturedSelection, ControlKind, ControlSnapshot, ExpectedState,
        ReplaceError, TargetIdentity, MAX_BODY_UNITS, MAX_SELECTION_UNITS,
    };
    use super::{control_kind, style_rejection};
    use std::ops::Range;
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetClassNameW, GetForegroundWindow, GetGUIThreadInfo, GetWindowLongPtrW,
        GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowUnicode, IsWindowVisible,
        SendMessageTimeoutW, GUITHREADINFO, GWL_STYLE, SMTO_ABORTIFHUNG, WM_GETTEXT,
        WM_GETTEXTLENGTH,
    };

    const EM_SETSEL: u32 = 0x00B1;
    const EM_GETSEL: u32 = 0x00B0;
    const EM_REPLACESEL: u32 = 0x00C2;
    const EM_GETLIMITTEXT: u32 = 0x00D5;

    fn send(hwnd: HWND, msg: u32, w: usize, l: isize) -> Option<usize> {
        let mut r = 0usize;
        let ok = unsafe { SendMessageTimeoutW(hwnd, msg, w, l, SMTO_ABORTIFHUNG, 300, &mut r) };
        (ok != 0).then_some(r)
    }

    fn class_name(hwnd: HWND) -> Option<String> {
        let mut buf = [0u16; 128];
        let n = unsafe { GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32) };
        if n <= 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..n as usize]))
    }

    fn control_style(hwnd: HWND) -> isize {
        unsafe { GetWindowLongPtrW(hwnd, GWL_STYLE) }
    }

    fn read_control(hwnd: HWND) -> Result<(Vec<u16>, Range<usize>), ReplaceError> {
        let (mut start, mut end) = (0u32, 0u32);
        send(
            hwnd,
            EM_GETSEL,
            &mut start as *mut u32 as usize,
            &mut end as *mut u32 as isize,
        )
        .ok_or(ReplaceError::TargetUnavailable)?;
        let (start, end) = (start as usize, end as usize);
        if end < start {
            return Err(ReplaceError::InvalidRange);
        }
        let len = send(hwnd, WM_GETTEXTLENGTH, 0, 0).ok_or(ReplaceError::TargetUnavailable)?;
        if len > MAX_BODY_UNITS || end > len {
            return Err(ReplaceError::TargetUnavailable);
        }
        if len == 0 {
            return Ok((Vec::new(), 0..0));
        }
        let mut buf = vec![0u16; len + 1];
        let got = send(hwnd, WM_GETTEXT, buf.len(), buf.as_mut_ptr() as isize)
            .ok_or(ReplaceError::TargetUnavailable)?;
        let got = got.min(len);
        buf.truncate(got);
        if end > got {
            return Err(ReplaceError::InvalidRange);
        }
        Ok((buf, start..end))
    }

    fn foreground_pid(hwnd: HWND) -> u32 {
        let mut pid = 0u32;
        unsafe {
            GetWindowThreadProcessId(hwnd, &mut pid);
        }
        pid
    }

    pub(super) fn capture_current(expected: &[u16]) -> Result<CapturedSelection, ReplaceError> {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.is_null() {
                return Err(ReplaceError::TargetUnavailable);
            }
            let mut pid = 0u32;
            let tid = GetWindowThreadProcessId(fg, &mut pid);
            if tid == 0 || pid == 0 || pid == std::process::id() {
                return Err(ReplaceError::FocusElsewhere);
            }
            let mut gi: GUITHREADINFO = std::mem::zeroed();
            gi.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
            if GetGUIThreadInfo(tid, &mut gi) == 0 || gi.hwndFocus.is_null() {
                return Err(ReplaceError::TargetUnavailable);
            }
            let control = gi.hwndFocus;
            if foreground_pid(control) != pid {
                return Err(ReplaceError::TargetMismatch);
            }
            let class = class_name(control).ok_or(ReplaceError::TargetUnavailable)?;
            let kind = control_kind(&class).ok_or(ReplaceError::Unsupported)?;
            // 富文本可能丢格式、ANSI 控件可能转码；只允许 Unicode 普通 Edit。
            if kind != ControlKind::Edit || IsWindowUnicode(control) == 0 {
                return Err(ReplaceError::Unsupported);
            }
            if let Some(err) = style_rejection(control_style(control)) {
                return Err(err);
            }
            if IsWindowVisible(fg) == 0 || IsIconic(fg) != 0 || IsWindowEnabled(control) == 0 {
                return Err(ReplaceError::TargetUnavailable);
            }
            let (full_text, selection) = read_control(control)?;
            let selected = full_text
                .get(selection.clone())
                .ok_or(ReplaceError::InvalidRange)?;
            if selected != expected {
                return Err(ReplaceError::SelectionChanged);
            }
            if selected.is_empty() || selected.len() > MAX_SELECTION_UNITS {
                return Err(ReplaceError::SelectionChanged);
            }
            Ok(CapturedSelection {
                identity: TargetIdentity {
                    pid,
                    window: fg as usize,
                    control: control as usize,
                    class,
                    kind,
                },
                full_text,
                selection,
                password: false,
                read_only: false,
            })
        }
    }

    pub(super) fn read(
        target: &TargetIdentity,
        own_pid: u32,
    ) -> Result<ControlSnapshot, ReplaceError> {
        unsafe {
            if target.pid == own_pid {
                return Err(ReplaceError::TargetMismatch);
            }
            let window = target.window as HWND;
            let control = target.control as HWND;
            if IsWindow(window) == 0 || IsWindow(control) == 0 {
                return Err(ReplaceError::TargetUnavailable);
            }
            if IsWindowVisible(window) == 0
                || IsIconic(window) != 0
                || IsWindowEnabled(control) == 0
            {
                return Err(ReplaceError::TargetUnavailable);
            }
            if foreground_pid(window) != target.pid || foreground_pid(control) != target.pid {
                return Err(ReplaceError::TargetMismatch);
            }
            let class = class_name(control).ok_or(ReplaceError::TargetUnavailable)?;
            let kind = control_kind(&class).ok_or(ReplaceError::TargetMismatch)?;
            if kind != ControlKind::Edit || IsWindowUnicode(control) == 0 {
                return Err(ReplaceError::Unsupported);
            }
            if kind != target.kind || !class.eq_ignore_ascii_case(target.class.as_str()) {
                return Err(ReplaceError::TargetMismatch);
            }
            if let Some(err) = style_rejection(control_style(control)) {
                return Err(err);
            }
            let fg = GetForegroundWindow();
            if fg.is_null() {
                return Err(ReplaceError::FocusElsewhere);
            }
            let fg_pid = foreground_pid(fg);
            if fg == window {
                let mut pid = 0u32;
                let tid = GetWindowThreadProcessId(fg, &mut pid);
                let mut gi: GUITHREADINFO = std::mem::zeroed();
                gi.cbSize = std::mem::size_of::<GUITHREADINFO>() as u32;
                if tid == 0
                    || GetGUIThreadInfo(tid, &mut gi) == 0
                    || gi.hwndFocus.is_null()
                    || gi.hwndFocus != control
                {
                    return Err(ReplaceError::FocusMoved);
                }
            } else if fg_pid != own_pid {
                // 只有源应用或本应用（用户点对话里的替换/撤销按钮）在前台才允许继续。
                return Err(ReplaceError::FocusElsewhere);
            }
            let (full_text, selection) = read_control(control)?;
            Ok(ControlSnapshot {
                identity: target.clone(),
                full_text,
                selection,
                password: false,
                read_only: false,
            })
        }
    }

    pub(super) fn replace_verified(
        expect: &ExpectedState,
        replacement: &[u16],
        own_pid: u32,
    ) -> Result<(), ReplaceError> {
        if replacement.contains(&0) {
            return Err(ReplaceError::InvalidCandidate);
        }
        let snapshot = read(&expect.identity, own_pid)?;
        verify_expected(expect, &snapshot)?;
        let new_len = snapshot
            .full_text
            .len()
            .saturating_sub(expect.selection.len())
            .saturating_add(replacement.len());
        if new_len > MAX_BODY_UNITS {
            return Err(ReplaceError::TooLong);
        }
        let control = expect.identity.control as HWND;
        let limit = send(control, EM_GETLIMITTEXT, 0, 0).ok_or(ReplaceError::TargetUnavailable)?;
        if limit != 0 && new_len > limit {
            return Err(ReplaceError::TooLong);
        }
        send(
            control,
            EM_SETSEL,
            expect.selection.start,
            expect.selection.end as isize,
        )
        .ok_or(ReplaceError::WriteFailed)?;
        let mut buf = replacement.to_vec();
        buf.push(0);
        // wParam=1 允许撤销，保留目标控件自己的原生撤销栈。
        send(control, EM_REPLACESEL, 1, buf.as_ptr() as isize).ok_or(ReplaceError::WriteFailed)?;
        Ok(())
    }
}

#[cfg(windows)]
impl ControlBackend for WinEditBackend {
    fn capture_current(&mut self, expected: &[u16]) -> Result<CapturedSelection, ReplaceError> {
        win::capture_current(expected)
    }

    fn read(
        &mut self,
        target: &TargetIdentity,
        own_pid: u32,
    ) -> Result<ControlSnapshot, ReplaceError> {
        win::read(target, own_pid)
    }

    fn replace_verified(
        &mut self,
        expect: &ExpectedState,
        replacement: &[u16],
        own_pid: u32,
    ) -> Result<(), ReplaceError> {
        win::replace_verified(expect, replacement, own_pid)
    }
}

#[cfg(not(windows))]
impl ControlBackend for WinEditBackend {
    fn capture_current(&mut self, _expected: &[u16]) -> Result<CapturedSelection, ReplaceError> {
        Err(ReplaceError::Unsupported)
    }

    fn read(
        &mut self,
        _target: &TargetIdentity,
        _own_pid: u32,
    ) -> Result<ControlSnapshot, ReplaceError> {
        Err(ReplaceError::Unsupported)
    }

    fn replace_verified(
        &mut self,
        _expect: &ExpectedState,
        _replacement: &[u16],
        _own_pid: u32,
    ) -> Result<(), ReplaceError> {
        Err(ReplaceError::Unsupported)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_only_edit_and_richedit() {
        assert_eq!(control_kind("Edit"), Some(ControlKind::Edit));
        assert_eq!(control_kind("edit"), Some(ControlKind::Edit));
        assert_eq!(control_kind("RichEdit20W"), Some(ControlKind::RichEdit));
        assert_eq!(control_kind("ComboBox"), None);
        assert_eq!(control_kind("Chrome_WidgetWin_1"), None);
    }

    #[test]
    fn rejects_password_readonly_and_disabled_styles() {
        assert_eq!(
            style_rejection(ES_PASSWORD),
            Some(ReplaceError::PasswordProtected)
        );
        assert_eq!(
            style_rejection(ES_PASSWORD | ES_READONLY),
            Some(ReplaceError::PasswordProtected)
        );
        assert_eq!(style_rejection(ES_READONLY), Some(ReplaceError::ReadOnly));
        assert_eq!(
            style_rejection(WS_DISABLED),
            Some(ReplaceError::TargetUnavailable)
        );
        assert_eq!(style_rejection(0), None);
    }

    #[test]
    fn rejects_content_altering_edit_styles() {
        assert_eq!(style_rejection(ES_NUMBER), Some(ReplaceError::Unsupported));
        assert_eq!(
            style_rejection(ES_UPPERCASE),
            Some(ReplaceError::Unsupported)
        );
        assert_eq!(
            style_rejection(ES_LOWERCASE),
            Some(ReplaceError::Unsupported)
        );
        assert_eq!(
            style_rejection(ES_OEMCONVERT),
            Some(ReplaceError::Unsupported)
        );
        assert_eq!(
            style_rejection(ES_NUMBER | ES_UPPERCASE),
            Some(ReplaceError::Unsupported)
        );
    }
}
