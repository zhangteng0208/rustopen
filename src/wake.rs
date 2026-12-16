//! 把窗口从后台/最小化捞到前台，只用 Win32，不碰 GPUI 的借用。
//!
//! 为什么单独一层：`tick` 是在 `this.update(cx, ...)` 里面跑的，此刻整个 App 已经被
//! 可变借走了。如果在里面再调 `window.activate_window()`（内部走 `handle.update`），
//! 就是同一份 App 的二次可变借用 —— gpui 的 RefCell 会直接 panic，而这条 panic 发生在
//! WndProc 回调里，属于「不能 unwind 的函数」，进程当场 abort。
//! 表现就是：开着一个窗口，双击另一个文件，界面闪一下没了/毫无反应。
//!
//! 所以这里绕开 GPUI，拿 HWND 直接对系统窗口操作。`SetForegroundWindow` 受前台锁
//! 限制，先用 `AttachThreadInput` 把当前线程挂到前台窗口线程上，这是 Windows 上
//! 绕过该限制的标准做法（后再解除挂接，避免影响输入队列）。

#[cfg(windows)]
pub fn bring_to_front(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::System::Threading::{
        AttachThreadInput, GetCurrentThreadId,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, IsWindow,
        IsWindowVisible, SetForegroundWindow, ShowWindowAsync, SW_RESTORE, SW_SHOW,
    };

    if hwnd == 0 {
        return;
    }
    let handle = HWND(hwnd as *mut core::ffi::c_void);
    unsafe {
        if !IsWindow(Some(handle)).as_bool() {
            return;
        }
        // 最小化时 gpui 不出帧，队列会一直躺着，所以必须先还原。
        if IsIconic(handle).as_bool() {
            let _ = ShowWindowAsync(handle, SW_RESTORE);
        }
        if !IsWindowVisible(handle).as_bool() {
            let _ = ShowWindowAsync(handle, SW_SHOW);
        }

        let foreground = GetForegroundWindow();
        let current_thread = GetCurrentThreadId();
        let foreground_thread = if foreground.0.is_null() {
            0
        } else {
            GetWindowThreadProcessId(foreground, None)
        };
        let attached = foreground_thread != 0
            && foreground_thread != current_thread
            && AttachThreadInput(current_thread, foreground_thread, true).as_bool();

        let _ = SetForegroundWindow(handle);
        let _ = BringWindowToTop(handle);

        if attached {
            let _ = AttachThreadInput(current_thread, foreground_thread, false);
        }
    }
}

#[cfg(not(windows))]
pub fn bring_to_front(_hwnd: isize) {}

/// 在独立线程里把窗口捞到前台。
///
/// 调用点（`tick`）跑在 `this.update(cx, ...)` 内部，App 正处于可变借用中。
/// `SetForegroundWindow`/`ShowWindowAsync` 会让系统同步回调我们的 WndProc，
/// 而 gpui 的 WndProc 会去 `handle.update` —— 那就是在借用期间再次进入 App，
/// 触发 `RefCell already borrowed`，并在「不能 unwind 的函数」里 abort。
/// 丢给独立线程 + 一小段延迟，等这次 tick 返回、借用释放之后再动窗口。
pub fn bring_to_front_async(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(30));
        bring_to_front(hwnd);
    });
}

/// 托盘菜单的「显示/隐藏」：隐藏时保留标签、编辑历史和热键；再次点击重新显示。
#[cfg(windows)]
fn toggle_from_tray(hwnd: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindow, IsWindowVisible, ShowWindowAsync, SW_HIDE,
    };
    if hwnd == 0 {
        return;
    }
    let handle = HWND(hwnd as *mut core::ffi::c_void);
    unsafe {
        if !IsWindow(Some(handle)).as_bool() {
            return;
        }
        if IsWindowVisible(handle).as_bool() && !IsIconic(handle).as_bool() {
            let _ = ShowWindowAsync(handle, SW_HIDE);
        } else {
            bring_to_front(hwnd);
        }
    }
}

#[cfg(not(windows))]
fn toggle_from_tray(_hwnd: isize) {}

pub fn toggle_window_async(hwnd: isize) {
    if hwnd == 0 {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(30));
        toggle_from_tray(hwnd);
    });
}
