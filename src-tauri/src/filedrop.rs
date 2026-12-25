//! 拖文件到小球上（Windows）。
//!
//! 为什么不用 Tauri 自带的拖放事件（前端 `onDragDropEvent`）：wry 只在建 WebView 的那一刻，
//! 把自己的 IDropTarget 挂到当时已有的 WebView2 子窗口上，同时调 `SetAllowExternalDrop(false)` 让 WebView2 自己不接。
//! 小球窗口是 `visible: false` + `focus: false` 建出来的（启动时先藏着，摆好位置再显示），这时 WebView2 的子窗口还没建好，
//! wry 一个也没挂上；WebView2 自己又不接 —— 拖文件到球上，指针就是禁止符，前端一个 enter 都收不到
//! （同一个问题见 tauri-apps/tauri#14643、tauri-apps/wry#1638）。
//!
//! 这里在窗口显示后（分几次，等 WebView2 的子窗口建好）以及窗口每次变大小时，把小球窗口和它所有子窗口都挂上自己的
//! IDropTarget：带文件进来就显示「复制」指针，并把 enter / over / leave / drop 以 `filedrop` 事件发给小球窗口，
//! 载荷和 Tauri 的拖放事件同形（`type`、`paths`、`position` 是窗口客户区里的物理像素），前端一套代码处理。

// 只有 Windows 用得到 Gate / DropEvent（别的平台走 Tauri 自带的拖放事件）；测试在各平台都跑
#![cfg_attr(not(windows), allow(dead_code))]

use serde::Serialize;

/// 窗口客户区里的位置（物理像素）
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Pos {
    pub x: i32,
    pub y: i32,
}

/// 发给小球窗口的 `filedrop` 事件
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum DropEvent {
    Enter { paths: Vec<String>, position: Pos },
    Over { position: Pos },
    Drop { paths: Vec<String>, position: Pos },
    Leave,
}

/// 一次拖放的状态：进来时带的是文件才接（返回 true = 指针显示「复制」），
/// 不是文件（拖的是文字、链接）就一直拒收，后面的 over / leave / drop 也不发
#[derive(Default)]
pub struct Gate {
    files: bool,
}

impl Gate {
    pub fn enter(&mut self, paths: Vec<String>, position: Pos) -> (bool, Option<DropEvent>) {
        self.files = !paths.is_empty();
        if self.files {
            (true, Some(DropEvent::Enter { paths, position }))
        } else {
            (false, None)
        }
    }

    pub fn over(&self, position: Pos) -> (bool, Option<DropEvent>) {
        (
            self.files,
            self.files.then_some(DropEvent::Over { position }),
        )
    }

    pub fn leave(&mut self) -> Option<DropEvent> {
        std::mem::take(&mut self.files).then_some(DropEvent::Leave)
    }

    /// 松手：进来时是文件才算数；万一松手时又读不到文件，就当离开，让小球恢复原样
    pub fn drop(&mut self, paths: Vec<String>, position: Pos) -> (bool, Option<DropEvent>) {
        if !std::mem::take(&mut self.files) {
            return (false, None);
        }
        if paths.is_empty() {
            return (false, Some(DropEvent::Leave));
        }
        (true, Some(DropEvent::Drop { paths, position }))
    }
}

#[cfg(windows)]
pub use win::watch;

#[cfg(windows)]
mod win {
    use super::{DropEvent, Gate, Pos};
    use std::cell::RefCell;
    use tauri::{AppHandle, Emitter, Manager, WebviewWindow, WindowEvent};
    use windows62::core::{implement, Ref, BOOL};
    use windows62::Win32::Foundation::{HWND, LPARAM, POINT, POINTL};
    use windows62::Win32::Graphics::Gdi::ScreenToClient;
    use windows62::Win32::System::Com::{IDataObject, DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL};
    use windows62::Win32::System::Ole::{
        IDropTarget, IDropTarget_Impl, OleInitialize, RegisterDragDrop, ReleaseStgMedium,
        RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY, DROPEFFECT_NONE,
    };
    use windows62::Win32::System::SystemServices::MODIFIERKEYS_FLAGS;
    use windows62::Win32::UI::Shell::{DragQueryFileW, HDROP};
    use windows62::Win32::UI::WindowsAndMessaging::{
        EnumChildWindows, GetClassNameW, GetWindowThreadProcessId, IsWindow,
    };

    /// 窗口显示后隔多久各挂一次（毫秒）：WebView2 的子窗口是异步建的，什么时候建好说不准
    const RETRY_MS: [u64; 7] = [0, 200, 500, 1000, 2000, 4000, 8000];

    #[implement(IDropTarget)]
    struct Target {
        /// 小球窗口（顶层）的 HWND：位置换算成它的客户区坐标
        top: isize,
        app: AppHandle,
        gate: RefCell<Gate>,
    }

    impl Target {
        fn client(&self, pt: &POINTL) -> Pos {
            let mut p = POINT { x: pt.x, y: pt.y };
            unsafe {
                let _ = ScreenToClient(HWND(self.top as _), &mut p);
            }
            Pos { x: p.x, y: p.y }
        }

        fn feedback(
            &self,
            pt: &POINTL,
            effect: *mut DROPEFFECT,
            (ok, ev): (bool, Option<DropEvent>),
        ) {
            let inside = crate::stage::accepts_drop(pt.x, pt.y);
            set_effect(effect, ok && inside);
            // Keep the OLE session alive: the pointer can re-enter a valid target.
            self.send(if inside {
                ev
            } else {
                ev.map(|_| DropEvent::Leave)
            });
        }

        fn send(&self, ev: Option<DropEvent>) {
            if let Some(ev) = ev {
                let _ = self.app.emit_to("main", "filedrop", ev);
            }
        }
    }

    fn set_effect(p: *mut DROPEFFECT, ok: bool) {
        if !p.is_null() {
            unsafe { *p = if ok { DROPEFFECT_COPY } else { DROPEFFECT_NONE } };
        }
    }

    /// 拖进来的文件路径（CF_HDROP）；拖的不是文件就是空的
    fn files(data: Ref<'_, IDataObject>) -> Vec<String> {
        let Some(data) = data.as_ref() else {
            return vec![];
        };
        let fmt = FORMATETC {
            cfFormat: CF_HDROP.0,
            ptd: std::ptr::null_mut(),
            dwAspect: DVASPECT_CONTENT.0,
            lindex: -1,
            tymed: TYMED_HGLOBAL.0 as u32,
        };
        let Ok(mut medium) = (unsafe { data.GetData(&fmt) }) else {
            return vec![];
        };
        let mut out = vec![];
        unsafe {
            let hdrop = HDROP(medium.u.hGlobal.0);
            for i in 0..DragQueryFileW(hdrop, u32::MAX, None) {
                let len = DragQueryFileW(hdrop, i, None) as usize;
                let mut buf = vec![0u16; len + 1];
                DragQueryFileW(hdrop, i, Some(&mut buf));
                out.push(String::from_utf16_lossy(&buf[..len]));
            }
            ReleaseStgMedium(&mut medium);
        }
        out
    }

    #[allow(non_snake_case)]
    impl IDropTarget_Impl for Target_Impl {
        fn DragEnter(
            &self,
            data: Ref<'_, IDataObject>,
            _keys: MODIFIERKEYS_FLAGS,
            pt: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> windows62::core::Result<()> {
            let result = self.gate.borrow_mut().enter(files(data), self.client(pt));
            self.feedback(pt, effect, result);
            Ok(())
        }

        fn DragOver(
            &self,
            _keys: MODIFIERKEYS_FLAGS,
            pt: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> windows62::core::Result<()> {
            let result = self.gate.borrow().over(self.client(pt));
            self.feedback(pt, effect, result);
            Ok(())
        }

        fn DragLeave(&self) -> windows62::core::Result<()> {
            let ev = self.gate.borrow_mut().leave();
            self.send(ev);
            Ok(())
        }

        fn Drop(
            &self,
            data: Ref<'_, IDataObject>,
            _keys: MODIFIERKEYS_FLAGS,
            pt: &POINTL,
            effect: *mut DROPEFFECT,
        ) -> windows62::core::Result<()> {
            let result = self.gate.borrow_mut().drop(files(data), self.client(pt));
            self.feedback(pt, effect, result);
            Ok(())
        }
    }

    /// 挂过的窗口：只在主线程（窗口线程）上用
    struct Reg {
        target: IDropTarget,
        /// 挂上了的
        done: Vec<isize>,
        /// 挂不上、已经记过日志的（不重复写日志）
        failed: Vec<isize>,
    }

    thread_local! {
        static REG: RefCell<Option<Reg>> = const { RefCell::new(None) };
    }

    fn class_of(h: HWND) -> String {
        let mut buf = [0u16; 128];
        let n = unsafe { GetClassNameW(h, &mut buf) }.max(0) as usize;
        String::from_utf16_lossy(&buf[..n])
    }

    fn children(top: HWND) -> Vec<isize> {
        unsafe extern "system" fn add(h: HWND, l: LPARAM) -> BOOL {
            let v = unsafe { &mut *(l.0 as *mut Vec<isize>) };
            v.push(h.0 as isize);
            true.into()
        }
        let mut v: Vec<isize> = vec![];
        unsafe {
            let _ = EnumChildWindows(Some(top), Some(add), LPARAM(&mut v as *mut _ as isize));
        }
        v
    }

    /// 在主线程上调用：把顶层窗口和它所有子窗口（WebView2 的也算）都挂上我们的 IDropTarget，已挂过的跳过
    fn attach(app: &AppHandle, top: isize) {
        unsafe {
            // RegisterDragDrop 要求本线程做过 OleInitialize（tao 一般已经做过，再调一次只是加个计数）
            let _ = OleInitialize(None);
        }
        REG.with(|r| {
            let mut r = r.borrow_mut();
            let reg = r.get_or_insert_with(|| Reg {
                target: Target {
                    top,
                    app: app.clone(),
                    gate: RefCell::new(Gate::default()),
                }
                .into(),
                done: vec![],
                failed: vec![],
            });
            reg.done
                .retain(|&h| unsafe { IsWindow(Some(HWND(h as _))) }.as_bool());
            let mut all = vec![top];
            all.extend(children(HWND(top as _)));
            for h in all {
                if reg.done.contains(&h) {
                    continue;
                }
                let hw = HWND(h as _);
                let mut pid = 0u32;
                unsafe { GetWindowThreadProcessId(hw, Some(&mut pid as *mut u32)) };
                let own = pid == std::process::id();
                unsafe {
                    let _ = RevokeDragDrop(hw);
                }
                match unsafe { RegisterDragDrop(hw, &reg.target) } {
                    Ok(()) => {
                        log::info!(
                            "拖文件：已接管窗口 {}（{h:#x}，{}）",
                            class_of(hw),
                            if own { "本进程" } else { "别的进程" }
                        );
                        reg.done.push(h);
                        reg.failed.retain(|&f| f != h);
                    }
                    Err(e) if !reg.failed.contains(&h) => {
                        log::warn!(
                            "拖文件：窗口 {}（{h:#x}，{}）挂不上：{e}",
                            class_of(hw),
                            if own { "本进程" } else { "别的进程" }
                        );
                        reg.failed.push(h);
                    }
                    Err(_) => {}
                }
            }
        });
    }

    fn schedule(app: &AppHandle, top: isize) {
        let a = app.clone();
        let _ = app.run_on_main_thread(move || attach(&a, top));
    }

    /// 小球窗口显示之后调用一次
    pub fn watch(w: &WebviewWindow) {
        let Ok(h) = w.hwnd() else {
            log::warn!("拖文件：拿不到小球窗口的句柄，拖文件进来用不了");
            return;
        };
        let top = h.0 as isize;
        let app = w.app_handle().clone();
        {
            let app = app.clone();
            std::thread::spawn(move || {
                let mut last = 0;
                for ms in RETRY_MS {
                    std::thread::sleep(std::time::Duration::from_millis(ms - last));
                    last = ms;
                    schedule(&app, top);
                }
            });
        }
        // 展开、收起、悬停入口都会改窗口大小；WebView2 换了子窗口时这里补挂上
        w.on_window_event(move |e| {
            if matches!(e, WindowEvent::Resized(_) | WindowEvent::Focused(true)) {
                schedule(&app, top);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: Pos = Pos { x: 40, y: 52 };

    #[test]
    fn event_payload_matches_tauri_drag_drop_shape() {
        let v = serde_json::to_value(DropEvent::Enter {
            paths: vec![r"C:\Users\j\季度复盘.txt".into()],
            position: P,
        })
        .unwrap();
        assert_eq!(
            v,
            serde_json::json!({"type": "enter", "paths": [r"C:\Users\j\季度复盘.txt"], "position": {"x": 40, "y": 52}})
        );
        assert_eq!(
            serde_json::to_value(DropEvent::Over { position: P }).unwrap(),
            serde_json::json!({"type": "over", "position": {"x": 40, "y": 52}})
        );
        assert_eq!(
            serde_json::to_value(DropEvent::Leave).unwrap(),
            serde_json::json!({"type": "leave"})
        );
        assert_eq!(
            serde_json::to_value(DropEvent::Drop {
                paths: vec!["/a.md".into()],
                position: P
            })
            .unwrap()["type"],
            "drop"
        );
    }

    #[test]
    fn files_are_accepted_and_followed_through() {
        let mut g = Gate::default();
        let (ok, ev) = g.enter(vec!["a.txt".into()], P);
        assert!(ok);
        assert!(matches!(ev, Some(DropEvent::Enter { .. })));
        assert_eq!(g.over(P), (true, Some(DropEvent::Over { position: P })));
        assert_eq!(
            g.drop(vec!["a.txt".into()], P),
            (
                true,
                Some(DropEvent::Drop {
                    paths: vec!["a.txt".into()],
                    position: P
                })
            )
        );
        // 松手后这次拖放就结束了：再来的 over / leave 不发
        assert_eq!(g.over(P), (false, None));
        assert_eq!(g.leave(), None);
    }

    #[test]
    fn non_files_are_refused_silently() {
        let mut g = Gate::default();
        assert_eq!(g.enter(vec![], P), (false, None));
        assert_eq!(g.over(P), (false, None));
        assert_eq!(g.leave(), None);
        assert_eq!(g.drop(vec!["a.txt".into()], P), (false, None));
    }

    #[test]
    fn leave_resets_and_empty_drop_becomes_leave() {
        let mut g = Gate::default();
        g.enter(vec!["a.txt".into()], P);
        assert_eq!(g.leave(), Some(DropEvent::Leave));
        assert_eq!(g.over(P), (false, None));
        g.enter(vec!["a.txt".into()], P);
        assert_eq!(g.drop(vec![], P), (false, Some(DropEvent::Leave)));
    }
}
