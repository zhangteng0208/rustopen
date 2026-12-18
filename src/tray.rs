//! Windows 通知区域（系统托盘）入口。
//!
//! 托盘跑在独立的 UI 线程上，只负责图标、菜单与消息；点击后通过通道交回
//! 文稿线程，避免在 GPUI 的 `tick` 借用期间重入窗口回调。

#[cfg(windows)]
mod imp {
    use std::sync::mpsc::{self, Receiver, Sender};
    use std::thread::JoinHandle;

    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::UI::Shell::{
        Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY,
        NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICON_VERSION_4,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
        DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, GetSystemMetrics,
        GetWindowLongPtrW, LoadIconW,
        LoadImageW, PostMessageW, PostQuitMessage, RegisterClassExW, RegisterWindowMessageW,
        SendMessageW, SetForegroundWindow, SetWindowLongPtrW, TrackPopupMenu, TranslateMessage,
        GWLP_USERDATA, HICON, IDI_APPLICATION, IMAGE_ICON, LR_DEFAULTCOLOR, MF_SEPARATOR,
        MF_STRING, MSG, SM_CXSMICON, SM_CYSMICON, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
        TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_CLOSE, WM_COMMAND,
        WM_CONTEXTMENU, WM_DESTROY, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
        WNDCLASSEXW, WS_OVERLAPPED,
    };

    const ICON_ID: u32 = 1;
    const CALLBACK_MESSAGE: u32 = WM_APP + 41;
    const UPDATE_TIP_MESSAGE: u32 = WM_APP + 42;
    const MENU_SHOW: usize = 1001;
    const MENU_OPEN: usize = 1002;
    const MENU_EXIT: usize = 1003;
    const MENU_SETTINGS: usize = 1004;

    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum TrayCommand {
        ToggleShow,
        OpenFile,
        Settings,
        Quit,
    }

    struct TrayState {
        hwnd: HWND,
        sender: Sender<TrayCommand>,
        icon: HICON,
        owns_icon: bool,
        taskbar_created: u32,
        tip: Vec<u16>,
    }

    unsafe extern "system" fn window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayState;
        if state.is_null() {
            return DefWindowProcW(hwnd, msg, wparam, lparam);
        }
        match msg {
            CALLBACK_MESSAGE => {
                let event = (lparam.0 as u32) & 0xffff;
                if matches!(
                    event,
                    WM_LBUTTONUP | WM_LBUTTONDBLCLK | WM_CONTEXTMENU | WM_RBUTTONUP
                ) {
                    if event == WM_LBUTTONUP || event == WM_LBUTTONDBLCLK {
                        let _ = (*state).sender.send(TrayCommand::ToggleShow);
                    } else {
                        show_menu(&*state);
                    }
                }
                LRESULT(0)
            }
            UPDATE_TIP_MESSAGE => {
                // 指针由调用方 Box::into_raw 传来，处理完即收回。
                if lparam.0 != 0 {
                    let text = unsafe { Box::from_raw(lparam.0 as *mut Vec<u16>) };
                    (*state).tip = *text;
                    set_tip(&*state);
                }
                LRESULT(0)
            }
            WM_COMMAND => {
                match wparam.0 & 0xffff {
                    MENU_SHOW => {
                        let _ = (*state).sender.send(TrayCommand::ToggleShow);
                    }
                    MENU_OPEN => {
                        let _ = (*state).sender.send(TrayCommand::OpenFile);
                    }
                    MENU_SETTINGS => {
                        let _ = (*state).sender.send(TrayCommand::Settings);
                    }
                    MENU_EXIT => {
                        let _ = (*state).sender.send(TrayCommand::Quit);
                    }
                    _ => {}
                }
                LRESULT(0)
            }
            WM_CLOSE => {
                unsafe {
                    let mut data: NOTIFYICONDATAW = std::mem::zeroed();
                    data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                    data.hWnd = hwnd;
                    data.uID = ICON_ID;
                    let _ = Shell_NotifyIconW(NIM_DELETE, &data);
                    if (*state).owns_icon {
                        let _ = DestroyIcon((*state).icon);
                    }
                    let _ = DestroyWindow(hwnd);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ if msg == (*state).taskbar_created && msg != 0 => {
                add_icon(&*state);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, msg, wparam, lparam),
        }
    }

    fn tooltip_data(state: &TrayState) -> NOTIFYICONDATAW {
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = state.hwnd;
        data.uID = ICON_ID;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = CALLBACK_MESSAGE;
        data.hIcon = state.icon;
        let len = state.tip.len().min(data.szTip.len().saturating_sub(1));
        data.szTip[..len].copy_from_slice(&state.tip[..len]);
        data
    }

    fn add_icon(state: &TrayState) {
        let data = tooltip_data(state);
        unsafe {
            if Shell_NotifyIconW(NIM_ADD, &data).as_bool() {
                let mut version = data;
                version.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &version);
            }
        }
    }

    fn set_tip(state: &TrayState) {
        let data = tooltip_data(state);
        unsafe {
            let _ = Shell_NotifyIconW(NIM_MODIFY, &data);
        }
    }

    fn show_menu(state: &TrayState) {
        unsafe {
            let Ok(menu) = CreatePopupMenu() else { return };
            let _ = AppendMenuW(menu, MF_STRING, MENU_SHOW, w!("显示/隐藏 RustOpen"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_OPEN, w!("打开文件…"));
            let _ = AppendMenuW(menu, MF_STRING, MENU_SETTINGS, w!("设置…"));
            let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
            let _ = AppendMenuW(menu, MF_STRING, MENU_EXIT, w!("退出 RustOpen"));
            let mut point = POINT::default();
            let _ = GetCursorPos(&mut point);
            // TrackPopupMenu 在菜单消失前阻塞本线程；这是托盘线程自己的消息循环。
            let _ = SetForegroundWindow(state.hwnd);
            let picked = TrackPopupMenu(
                menu,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_LEFTALIGN,
                point.x,
                point.y,
                Some(0),
                state.hwnd,
                None,
            );
            let _ = PostMessageW(Some(state.hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyMenu(menu);
            if picked.0 != 0 {
                let _ = SendMessageW(
                    state.hwnd,
                    WM_COMMAND,
                    Some(WPARAM(picked.0 as usize)),
                    Some(LPARAM(0)),
                );
            }
        }
    }

    pub struct Tray {
        hwnd: HWND,
        join: Option<JoinHandle<()>>,
        receiver: Receiver<TrayCommand>,
    }

    impl Tray {
        pub fn start(app_hwnd: isize) -> Option<Self> {
            if app_hwnd == 0 {
                return None;
            }
            let (event_tx, event_rx) = mpsc::channel();
            let (hwnd_tx, hwnd_rx) = mpsc::channel();
            let join = std::thread::Builder::new()
                .name("rustopen-tray".to_string())
                .spawn(move || tray_thread(event_tx, hwnd_tx))
                .ok()?;
            let raw = hwnd_rx.recv_timeout(std::time::Duration::from_secs(3)).ok()??;
            let hwnd = HWND(raw as *mut core::ffi::c_void);
            Some(Self {
                hwnd,
                join: Some(join),
                receiver: event_rx,
            })
        }

        pub fn try_recv(&self) -> Option<TrayCommand> {
            self.receiver.try_recv().ok()
        }

        pub fn set_tip(&self, text: &str) {
            let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
            let raw = Box::into_raw(Box::new(wide));
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), UPDATE_TIP_MESSAGE, WPARAM(0), LPARAM(raw as isize));
            }
        }

        pub fn shutdown(&mut self) {
            if self.hwnd.0.is_null() {
                return;
            }
            unsafe {
                let _ = PostMessageW(Some(self.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            self.hwnd = HWND(std::ptr::null_mut());
            if let Some(join) = self.join.take() {
                let _ = join.join();
            }
        }
    }

    impl Drop for Tray {
        fn drop(&mut self) {
            self.shutdown();
        }
    }

    fn tray_thread(
        sender: Sender<TrayCommand>,
        ready: Sender<Option<isize>>,
    ) {
        unsafe {
            let class_name = windows::core::HSTRING::from("RustOpenTrayWindow");
            let instance = GetModuleHandleW(None).unwrap_or_default();
            let class = WNDCLASSEXW {
                cbSize: std::mem::size_of::<WNDCLASSEXW>() as u32,
                lpfnWndProc: Some(window_proc),
                hInstance: windows::Win32::Foundation::HINSTANCE(instance.0),
                lpszClassName: windows::core::PCWSTR(class_name.as_ptr()),
                ..std::mem::zeroed()
            };
            if RegisterClassExW(&class) == 0 {
                let _ = ready.send(None);
                return;
            }
            let Ok(hwnd) = CreateWindowExW(
                Default::default(),
                windows::core::PCWSTR(class_name.as_ptr()),
                w!("RustOpen tray"),
                WS_OVERLAPPED,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(windows::Win32::Foundation::HINSTANCE(instance.0)),
                None,
            ) else {
                let _ = ready.send(None);
                return;
            };
            // 资源 1 是 build.rs 嵌入的 rustopen.ico。按当前系统的小图标尺寸
            // 选帧，避免高 DPI 下拿 16 px 再放大，也区别于系统通用应用图标。
            let (icon, owns_icon) = match LoadImageW(
                Some(windows::Win32::Foundation::HINSTANCE(instance.0)),
                PCWSTR(ICON_ID as usize as *const u16),
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_DEFAULTCOLOR,
            ) {
                Ok(handle) => (HICON(handle.0), true),
                Err(_) => (LoadIconW(None, IDI_APPLICATION).unwrap_or_default(), false),
            };
            let taskbar_created = RegisterWindowMessageW(w!("TaskbarCreated"));
            let tip: Vec<u16> = "RustOpen".encode_utf16().chain(std::iter::once(0)).collect();
            let state = Box::into_raw(Box::new(TrayState {
                hwnd,
                sender,
                icon,
                owns_icon,
                taskbar_created,
                tip,
            }));
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state as isize);
            add_icon(&*state);
            let _ = ready.send(Some(hwnd.0 as isize));
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            drop(Box::from_raw(state));
        }
    }
}

pub use imp::{Tray, TrayCommand};
