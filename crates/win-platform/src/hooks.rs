use crate::windows_enum::hwnd_to_window_id;
use core_domain::WindowId;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, WPARAM};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::{
    PostMessageW, CHILDID_SELF, EVENT_OBJECT_DESTROY, EVENT_OBJECT_NAMECHANGE,
    EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_MINIMIZEEND, EVENT_SYSTEM_MINIMIZESTART, OBJID_WINDOW,
    WINEVENT_OUTOFCONTEXT, WINEVENT_SKIPOWNPROCESS,
};

const HOOK_RANGES: [(u32, u32); 4] = [
    (EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE),
    (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
    (EVENT_OBJECT_DESTROY, EVENT_OBJECT_DESTROY),
    (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
];

/// Lock-free filter for the up-to-2 tracked stage HWNDs and 1 recorded HWND checked inside
/// `win_event_proc`.
#[derive(Debug, Clone, Default)]
pub struct TrackedHwndFilter {
    slots: Arc<[AtomicU64; 3]>,
}

impl TrackedHwndFilter {
    /// Creates an empty filter matching no windows until `set_slots` or `set_record_slot` is called.
    pub fn new() -> Self {
        Self {
            slots: Arc::new([AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]),
        }
    }

    /// Updates the tracked primary (`a`) and secondary (`b`) stage window handles atomically per slot.
    /// Leaves the independent recording slot untouched.
    pub fn set_slots(&self, a: Option<WindowId>, b: Option<WindowId>) {
        self.slots[0].store(a.map_or(0, |id| id.0), Ordering::Release);
        self.slots[1].store(b.map_or(0, |id| id.0), Ordering::Release);
    }

    /// Updates the tracked recording window handle atomically without touching stage slots.
    pub fn set_record_slot(&self, record: Option<WindowId>) {
        self.slots[2].store(record.map_or(0, |id| id.0), Ordering::Release);
    }

    /// Returns `true` when `hwnd` is non-zero and matches any tracked stage or recording slot.
    pub fn contains(&self, hwnd: u64) -> bool {
        if hwnd == 0 {
            return false;
        }
        self.slots[0].load(Ordering::Acquire) == hwnd
            || self.slots[1].load(Ordering::Acquire) == hwnd
            || self.slots[2].load(Ordering::Acquire) == hwnd
    }
}

struct HookSlot {
    tx: crossbeam_channel::Sender<WinHookEvent>,
    notify_hwnd: isize,
    hook_msg: u32,
    filter: Option<TrackedHwndFilter>,
}

static HOOK_SLOTS: Mutex<Vec<(usize, Arc<HookSlot>)>> = Mutex::new(Vec::new());

/// Events captured out-of-context by Win32 `SetWinEventHook`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WinHookEvent {
    NameChanged(WindowId),
    MinimizeStart(WindowId),
    MinimizeEnd(WindowId),
    Destroyed(WindowId),
    ForegroundChanged(WindowId),
}

/// RAII guard for installed Win32 `SetWinEventHook` listeners (`UnhookWinEvent` on `Drop`).
pub struct WinEventHooks {
    hooks: Vec<HWINEVENTHOOK>,
}

impl WinEventHooks {
    /// Installs out-of-context `WinEvent` hooks (skipping own process) and forwards filtered
    /// events over `tx` without blocking, posting `hook_msg` to `notify_hwnd` when `try_send` succeeds.
    pub fn install(
        tx: crossbeam_channel::Sender<WinHookEvent>,
        notify_hwnd: isize,
        hook_msg: u32,
    ) -> windows::core::Result<Self> {
        Self::install_with_flags(
            tx,
            notify_hwnd,
            hook_msg,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            None,
        )
    }

    /// Installs out-of-context `WinEvent` hooks pre-filtering window lifecycle/title events
    /// against `filter` inside `win_event_proc` before queuing to `tx`.
    pub fn install_filtered(
        tx: crossbeam_channel::Sender<WinHookEvent>,
        notify_hwnd: isize,
        hook_msg: u32,
        filter: TrackedHwndFilter,
    ) -> windows::core::Result<Self> {
        Self::install_with_flags(
            tx,
            notify_hwnd,
            hook_msg,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            Some(filter),
        )
    }

    pub(crate) fn install_with_flags(
        tx: crossbeam_channel::Sender<WinHookEvent>,
        notify_hwnd: isize,
        hook_msg: u32,
        flags: u32,
        filter: Option<TrackedHwndFilter>,
    ) -> windows::core::Result<Self> {
        let slot = Arc::new(HookSlot {
            tx,
            notify_hwnd,
            hook_msg,
            filter,
        });
        let mut guard = Self {
            hooks: Vec::with_capacity(HOOK_RANGES.len()),
        };

        for (event_min, event_max) in HOOK_RANGES {
            let hook = unsafe {
                SetWinEventHook(
                    event_min,
                    event_max,
                    None,
                    Some(win_event_proc),
                    0,
                    0,
                    flags,
                )
            };
            if hook.is_invalid() {
                let err = windows::core::Error::from_thread();
                return Err(if err.code().is_ok() {
                    windows::core::Error::from_hresult(E_FAIL)
                } else {
                    err
                });
            }
            guard.hooks.push(hook);
            let mut slots = HOOK_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            slots.push((hook.0 as usize, Arc::clone(&slot)));
        }

        Ok(guard)
    }
}

impl Drop for WinEventHooks {
    fn drop(&mut self) {
        if self.hooks.is_empty() {
            return;
        }
        {
            let mut slots = HOOK_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
            slots.retain(|(handle, _)| !self.hooks.iter().any(|h| h.0 as usize == *handle));
        }
        for hook in self.hooks.drain(..) {
            if !hook.is_invalid() {
                unsafe {
                    let _ = UnhookWinEvent(hook);
                }
            }
        }
    }
}

fn map_win_event(event: u32, hwnd: HWND, id_object: i32, id_child: i32) -> Option<WinHookEvent> {
    if hwnd.is_invalid() {
        return None;
    }
    let window_id = hwnd_to_window_id(hwnd);
    match event {
        EVENT_OBJECT_NAMECHANGE => (id_object == OBJID_WINDOW.0 && id_child == CHILDID_SELF as i32)
            .then_some(WinHookEvent::NameChanged(window_id)),
        EVENT_OBJECT_DESTROY => (id_object == OBJID_WINDOW.0 && id_child == CHILDID_SELF as i32)
            .then_some(WinHookEvent::Destroyed(window_id)),
        EVENT_SYSTEM_MINIMIZESTART => Some(WinHookEvent::MinimizeStart(window_id)),
        EVENT_SYSTEM_MINIMIZEEND => Some(WinHookEvent::MinimizeEnd(window_id)),
        EVENT_SYSTEM_FOREGROUND => Some(WinHookEvent::ForegroundChanged(window_id)),
        _ => None,
    }
}

fn should_forward_hook_event(filter: Option<&TrackedHwndFilter>, ev: WinHookEvent) -> bool {
    let Some(filter) = filter else {
        return true;
    };
    match ev {
        WinHookEvent::ForegroundChanged(_) => true,
        WinHookEvent::NameChanged(id)
        | WinHookEvent::MinimizeStart(id)
        | WinHookEvent::MinimizeEnd(id)
        | WinHookEvent::Destroyed(id) => filter.contains(id.0),
    }
}

unsafe extern "system" fn win_event_proc(
    hwineventhook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _id_event_thread: u32,
    _dwms_event_time: u32,
) {
    let Some(hook_event) = map_win_event(event, hwnd, id_object, id_child) else {
        return;
    };

    let slot = {
        let slots = HOOK_SLOTS.lock().unwrap_or_else(|e| e.into_inner());
        slots
            .iter()
            .find(|(handle, _)| *handle == hwineventhook.0 as usize)
            .map(|(_, slot)| Arc::clone(slot))
    };

    let Some(slot) = slot else {
        return;
    };

    if !should_forward_hook_event(slot.filter.as_ref(), hook_event) {
        return;
    }

    if slot.tx.try_send(hook_event).is_ok() && slot.notify_hwnd != 0 {
        let target = HWND(slot.notify_hwnd as *mut c_void);
        let _ = PostMessageW(Some(target), slot.hook_msg, WPARAM(0), LPARAM(0));
    }
}

#[cfg(all(test, feature = "win-integration"))]
pub(crate) mod test_support {
    use core_domain::WindowId;
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use windows::core::PCWSTR;
    use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, PeekMessageW,
        RegisterClassExW, SetWindowTextW, TranslateMessage, UnregisterClassW, CW_USEDEFAULT, MSG,
        PM_REMOVE, WNDCLASSEXW, WS_OVERLAPPEDWINDOW,
    };

    static CLASS_COUNTER: AtomicUsize = AtomicUsize::new(1);

    unsafe extern "system" fn wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    pub(crate) struct SyntheticWindow {
        hwnd: HWND,
        class_name: Vec<u16>,
        hinstance: HINSTANCE,
    }

    impl SyntheticWindow {
        pub(crate) fn new(initial_title: &str) -> Self {
            let seq = CLASS_COUNTER.fetch_add(1, Ordering::Relaxed);
            let class_name: Vec<u16> = format!("ShareStageHookTest_{}_{seq}\0", std::process::id())
                .encode_utf16()
                .collect();
            let title_wide: Vec<u16> = initial_title
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let hinstance: HINSTANCE = unsafe { GetModuleHandleW(None).unwrap() }.into();

            let wc = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(wnd_proc),
                hInstance: hinstance,
                lpszClassName: PCWSTR(class_name.as_ptr()),
                ..Default::default()
            };
            let atom = unsafe { RegisterClassExW(&wc) };
            assert_ne!(atom, 0, "RegisterClassExW should succeed");

            let hwnd = unsafe {
                CreateWindowExW(
                    Default::default(),
                    PCWSTR(class_name.as_ptr()),
                    PCWSTR(title_wide.as_ptr()),
                    WS_OVERLAPPEDWINDOW,
                    CW_USEDEFAULT,
                    CW_USEDEFAULT,
                    200,
                    120,
                    None,
                    None,
                    Some(hinstance),
                    None::<*const c_void>,
                )
                .expect("CreateWindowExW should succeed")
            };

            Self {
                hwnd,
                class_name,
                hinstance,
            }
        }

        pub(crate) fn hwnd(&self) -> HWND {
            self.hwnd
        }

        pub(crate) fn window_id(&self) -> WindowId {
            WindowId(self.hwnd.0 as usize as u64)
        }

        pub(crate) fn set_title(&self, title: &str) {
            let wide: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
            unsafe {
                SetWindowTextW(self.hwnd, PCWSTR(wide.as_ptr()))
                    .expect("SetWindowTextW should succeed");
            }
        }

        pub(crate) fn pump_messages(&self) -> Vec<u32> {
            let mut msgs = Vec::new();
            let mut msg = MSG::default();
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    msgs.push(msg.message);
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            msgs
        }
    }

    impl Drop for SyntheticWindow {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyWindow(self.hwnd);
                let _ = UnregisterClassW(PCWSTR(self.class_name.as_ptr()), Some(self.hinstance));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::OBJID_CLIENT;

    #[test]
    fn event_mapper_filters_child_objects_and_maps_expected_events() {
        let hwnd = HWND(0x1234usize as *mut c_void);
        let id = WindowId(0x1234);

        assert_eq!(
            map_win_event(
                EVENT_OBJECT_NAMECHANGE,
                hwnd,
                OBJID_WINDOW.0,
                CHILDID_SELF as i32
            ),
            Some(WinHookEvent::NameChanged(id))
        );
        assert_eq!(
            map_win_event(
                EVENT_OBJECT_NAMECHANGE,
                hwnd,
                OBJID_CLIENT.0,
                CHILDID_SELF as i32
            ),
            None
        );
        assert_eq!(
            map_win_event(EVENT_OBJECT_NAMECHANGE, hwnd, OBJID_WINDOW.0, 1),
            None
        );
        assert_eq!(
            map_win_event(
                EVENT_OBJECT_DESTROY,
                hwnd,
                OBJID_WINDOW.0,
                CHILDID_SELF as i32
            ),
            Some(WinHookEvent::Destroyed(id))
        );
        assert_eq!(
            map_win_event(EVENT_OBJECT_DESTROY, hwnd, OBJID_WINDOW.0, 2),
            None
        );
        assert_eq!(
            map_win_event(EVENT_SYSTEM_MINIMIZESTART, hwnd, OBJID_WINDOW.0, 0),
            Some(WinHookEvent::MinimizeStart(id))
        );
        assert_eq!(
            map_win_event(EVENT_SYSTEM_MINIMIZEEND, hwnd, OBJID_WINDOW.0, 0),
            Some(WinHookEvent::MinimizeEnd(id))
        );
        assert_eq!(
            map_win_event(EVENT_SYSTEM_FOREGROUND, hwnd, OBJID_WINDOW.0, 0),
            Some(WinHookEvent::ForegroundChanged(id))
        );
        assert_eq!(
            map_win_event(EVENT_OBJECT_NAMECHANGE, HWND::default(), OBJID_WINDOW.0, 0),
            None
        );
    }

    #[test]
    fn tracked_hwnd_filter_drops_untracked_lifecycle_events_but_keeps_foreground() {
        let filter = TrackedHwndFilter::new();
        assert!(!filter.contains(0));
        assert!(!filter.contains(101));

        filter.set_slots(Some(WindowId(101)), Some(WindowId(202)));
        assert!(filter.contains(101));
        assert!(filter.contains(202));
        assert!(!filter.contains(999));

        assert!(should_forward_hook_event(
            Some(&filter),
            WinHookEvent::NameChanged(WindowId(101))
        ));
        assert!(should_forward_hook_event(
            Some(&filter),
            WinHookEvent::Destroyed(WindowId(202))
        ));
        assert!(!should_forward_hook_event(
            Some(&filter),
            WinHookEvent::NameChanged(WindowId(999))
        ));
        assert!(!should_forward_hook_event(
            Some(&filter),
            WinHookEvent::MinimizeStart(WindowId(999))
        ));
        assert!(!should_forward_hook_event(
            Some(&filter),
            WinHookEvent::MinimizeEnd(WindowId(999))
        ));
        assert!(!should_forward_hook_event(
            Some(&filter),
            WinHookEvent::Destroyed(WindowId(999))
        ));
        assert!(should_forward_hook_event(
            Some(&filter),
            WinHookEvent::ForegroundChanged(WindowId(999))
        ));

        filter.set_slots(Some(WindowId(202)), None);
        assert!(!filter.contains(101));
        assert!(filter.contains(202));
        assert!(should_forward_hook_event(
            None,
            WinHookEvent::NameChanged(WindowId(999))
        ));
    }

    #[test]
    fn tracked_hwnd_filter_tracks_record_slot_independently_of_stage_slots() {
        let filter = TrackedHwndFilter::new();
        filter.set_slots(Some(WindowId(101)), Some(WindowId(202)));
        filter.set_record_slot(Some(WindowId(303)));

        assert!(filter.contains(101));
        assert!(filter.contains(202));
        assert!(filter.contains(303));
        assert!(!filter.contains(404));

        filter.set_slots(None, None);
        assert!(!filter.contains(101));
        assert!(!filter.contains(202));
        assert!(filter.contains(303));

        filter.set_slots(Some(WindowId(101)), None);
        filter.set_record_slot(None);
        assert!(filter.contains(101));
        assert!(!filter.contains(303));
    }

    #[cfg(feature = "win-integration")]
    #[test]
    fn install_unhooks_cleanly_on_drop_and_try_send_never_blocks() {
        use crossbeam_channel::TryRecvError;
        use windows::Win32::UI::WindowsAndMessaging::WM_APP;

        let win = test_support::SyntheticWindow::new("Initial");
        let _ = win.pump_messages();

        // 1. Default install uses WINEVENT_SKIPOWNPROCESS and disconnects tx cleanly on drop.
        let (tx_skip, rx_skip) = crossbeam_channel::bounded(4);
        let hooks_skip = WinEventHooks::install(tx_skip, win.hwnd().0 as isize, WM_APP + 1)
            .expect("WinEventHooks::install should succeed");
        win.set_title("Own Process Title Change");
        let _ = win.pump_messages();
        assert_eq!(rx_skip.try_recv(), Err(TryRecvError::Empty));
        drop(hooks_skip);
        assert_eq!(rx_skip.try_recv(), Err(TryRecvError::Disconnected));

        // 2. Bounded(1) channel never blocks in WINEVENTPROC and only posts notify_hwnd when try_send succeeds.
        const WM_NOTIFY: u32 = WM_APP + 2;
        let (tx_bounded, rx_bounded) = crossbeam_channel::bounded(1);
        let hooks_bounded = WinEventHooks::install_with_flags(
            tx_bounded,
            win.hwnd().0 as isize,
            WM_NOTIFY,
            WINEVENT_OUTOFCONTEXT,
            None,
        )
        .expect("WinEventHooks::install_with_flags should succeed");

        win.set_title("First Change");
        let msgs_first = win.pump_messages();
        win.set_title("Second Change While Full");
        let msgs_second = win.pump_messages();

        let first = rx_bounded.try_recv().expect("first event queued");
        assert_eq!(first, WinHookEvent::NameChanged(win.window_id()));
        assert_eq!(rx_bounded.try_recv(), Err(TryRecvError::Empty));

        let notify_count = msgs_first
            .iter()
            .chain(msgs_second.iter())
            .filter(|&&m| m == WM_NOTIFY)
            .count();
        assert_eq!(
            notify_count, 1,
            "PostMessageW should run only when try_send succeeds"
        );

        drop(hooks_bounded);
        assert_eq!(rx_bounded.try_recv(), Err(TryRecvError::Disconnected));
    }
}
