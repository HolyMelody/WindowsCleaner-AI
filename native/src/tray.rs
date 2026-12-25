//! 托盘 + 单实例 + 关窗收进托盘。
//! 只用 user32/kernel32，不引第三方 crate。

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};

const WM_CLOSE: u32 = 0x0010;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_APP: u32 = 0x8000;
const GWLP_WNDPROC: i32 = -4;
const SW_HIDE: i32 = 0;
const SW_RESTORE: i32 = 9;
const NIM_ADD: u32 = 0;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 1;
const NIF_ICON: u32 = 2;
const NIF_TIP: u32 = 4;
const NIF_GUID: u32 = 0x10;
const ERROR_ALREADY_EXISTS: u32 = 183;
const WM_TRAY_QUIT: u32 = WM_APP + 2;
const HWND_BROADCAST: isize = 0xFFFF;
const HWND_TOPMOST: isize = -1;
const HWND_NOTOPMOST: isize = -2;
const SWP_NOSIZE: u32 = 0x0001;
const SWP_NOMOVE: u32 = 0x0002;
const SWP_SHOWWINDOW: u32 = 0x0040;

/// 托盘图标的固定身份。带 GUID 注册时，同一个 GUID 再注册就是覆盖，
/// 不会像 hwnd+uid 那样每启动一次就多一枚（强杀进程时尤其明显）。
const TRAY_GUID: [u8; 16] = [
    0x3A, 0x1B, 0x2C, 0x6F, 0x14, 0x8D, 0x77, 0x4C, 0x9A, 0x51, 0x2E, 0x9F, 0x0C, 0x4B, 0x7D, 0x31,
];

/// 跨进程的「把主窗口叫出来」消息：广播出去，哪个实例的主窗口收到就自己蹦出来。
/// 不靠标题找窗口，所以旧版/新版同时在也能叫出来。
static RELAY_MSG: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);

fn relay_msg() -> u32 {
    *RELAY_MSG.get_or_init(|| unsafe {
        let name = wide("Dustless.ShowMain.v1");
        RegisterWindowMessageW(name.as_ptr())
    })
}

pub static EXITING: AtomicBool = AtomicBool::new(false);
static CLOSE_TO_TRAY: AtomicBool = AtomicBool::new(true);

/// 设置里关掉「关窗收托盘」后，关窗就是退出。
pub fn set_close_to_tray(value: bool) {
    CLOSE_TO_TRAY.store(value, Ordering::SeqCst);
}
static OLD_PROC: AtomicIsize = AtomicIsize::new(0);

#[repr(C)]
struct WndClassW {
    style: u32,
    lpfn_wnd_proc: usize,
    cls_extra: i32,
    wnd_extra: i32,
    instance: isize,
    icon: isize,
    cursor: isize,
    background: isize,
    menu_name: *const u16,
    class_name: *const u16,
}

#[repr(C)]
struct NotifyIconDataW {
    cb_size: u32,
    hwnd: isize,
    uid: u32,
    flags: u32,
    callback_message: u32,
    icon: isize,
    tip: [u16; 128],
    state: u32,
    state_mask: u32,
    info: [u16; 256],
    version: u32,
    info_title: [u16; 64],
    info_flags: u32,
    guid: [u8; 16],
    balloon_icon: isize,
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(class: *const WndClassW) -> u16;
    fn CreateWindowExW(
        ex_style: u32,
        class_name: *const u16,
        window_name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: isize,
        menu: isize,
        instance: isize,
        param: *mut c_void,
    ) -> isize;
    fn DefWindowProcW(hwnd: isize, msg: u32, w: usize, l: isize) -> isize;
    fn CallWindowProcW(prev: isize, hwnd: isize, msg: u32, w: usize, l: isize) -> isize;
    fn GetMessageW(msg: *mut u8, hwnd: isize, min: u32, max: u32) -> i32;
    fn TranslateMessage(msg: *const u8) -> i32;
    fn DispatchMessageW(msg: *const u8) -> isize;
    fn EnumWindows(cb: unsafe extern "system" fn(isize, isize) -> i32, param: isize) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    fn GetWindowTextW(hwnd: isize, buf: *mut u16, max: i32) -> i32;
    fn ShowWindow(hwnd: isize, cmd: i32) -> i32;
    fn SetForegroundWindow(hwnd: isize) -> i32;
    fn SetWindowLongPtrW(hwnd: isize, index: i32, value: isize) -> isize;
    fn PostMessageW(hwnd: isize, msg: u32, w: usize, l: isize) -> i32;
    fn LoadIconW(instance: isize, name: *const u16) -> isize;
    fn Shell_NotifyIconW(action: u32, data: *const NotifyIconDataW) -> i32;
    fn CreatePopupMenu() -> isize;
    fn AppendMenuW(menu: isize, flags: u32, item: usize, text: *const u16) -> i32;
    fn TrackPopupMenu(
        menu: isize,
        flags: u32,
        x: i32,
        y: i32,
        reserved: i32,
        hwnd: isize,
        rect: *const c_void,
    ) -> i32;
    fn DestroyMenu(menu: isize) -> i32;
    fn GetCursorPos(point: *mut Point) -> i32;
    fn CreateIconFromResourceEx(
        bits: *const u8,
        size: u32,
        verbatim: i32,
        version: u32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> isize;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn SetWindowPos(
        hwnd: isize,
        after: isize,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> i32;
    fn PostQuitMessage(code: i32);
}

#[repr(C)]
struct Point {
    x: i32,
    y: i32,
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> isize;
    fn GetLastError() -> u32;
    fn CreateMutexW(attr: *const c_void, owner: i32, name: *const u16) -> isize;
}

fn wide(s: &str) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    std::ffi::OsStr::new(s).encode_wide().chain(Some(0)).collect()
}

static WANT_PID: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
static FOUND: AtomicIsize = AtomicIsize::new(0);

unsafe extern "system" fn find_cb(hwnd: isize, _param: isize) -> i32 {
    let mut pid: u32 = 0;
    GetWindowThreadProcessId(hwnd, &mut pid);
    if pid != WANT_PID.load(Ordering::SeqCst) {
        return 1;
    }
    let mut buf = [0u16; 64];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), 63);
    if n > 0 {
        let title = String::from_utf16_lossy(&buf[..n as usize]);
        if title == "Dustless" {
            FOUND.store(hwnd, Ordering::SeqCst);
            return 0;
        }
    }
    1
}

/// 找自己的主窗口（按 pid + 标题，FindWindowW 在这台机器上不灵）。
pub(crate) fn main_hwnd() -> isize {
    WANT_PID.store(std::process::id(), Ordering::SeqCst);
    FOUND.store(0, Ordering::SeqCst);
    unsafe {
        EnumWindows(find_cb, 0);
    }
    FOUND.load(Ordering::SeqCst)
}

unsafe extern "system" fn any_cb(hwnd: isize, _param: isize) -> i32 {
    let mut buf = [0u16; 64];
    let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), 63);
    if n > 0 && String::from_utf16_lossy(&buf[..n as usize]) == "Dustless" {
        FOUND.store(hwnd, Ordering::SeqCst);
        return 0;
    }
    1
}

/// 任意进程里的主窗口（第二个实例要把第一个顶出来，所以不能按自己的 pid 找）。
fn any_main_hwnd() -> isize {
    FOUND.store(0, Ordering::SeqCst);
    unsafe {
        EnumWindows(any_cb, 0);
    }
    FOUND.load(Ordering::SeqCst)
}
pub(crate) fn show_main() {
    // 先问一遍「谁的主窗口在」：同一进程内自己叫最省事。
    let hwnd = main_hwnd();
    if hwnd != 0 {
        show_self(hwnd);
        return;
    }
    // 不是自己的窗口（托盘里还活着上一个实例）：广播出去，让它自己出来。
    unsafe {
        PostMessageW(HWND_BROADCAST, relay_msg(), 0, 0);
    }
    let hwnd = any_main_hwnd();
    if hwnd != 0 {
        show_self(hwnd);
    }
}

/// 真正把窗口顶到人眼前。
/// 从托盘/后台叫窗口时，系统会压 SetForegroundWindow——先钉一下 topmost 再摘掉，
/// 是绕过去的老办法；摘掉这步不能省，否则窗口会一直压在所有程序上面。
fn show_self(hwnd: isize) {
    unsafe {
        ShowWindow(hwnd, SW_RESTORE);
        ShowWindow(hwnd, 5); // SW_SHOW
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW,
        );
        SetWindowPos(
            hwnd,
            HWND_NOTOPMOST,
            0,
            0,
            0,
            0,
            SWP_NOMOVE | SWP_NOSIZE,
        );
        SetForegroundWindow(hwnd);
    }
}

unsafe extern "system" fn tray_proc(hwnd: isize, msg: u32, w: usize, l: isize) -> isize {
    if msg == WM_APP + 1 {
        match l as u32 {
            WM_LBUTTONUP => show_main(),
            WM_RBUTTONUP => show_menu(hwnd),
            _ => {}
        }
        return 0;
    }
    // 退出前先走这里：让托盘线程的 GetMessage 返回 0，才会执行到 NIM_DELETE，
    // 否则每退一次就给自己留一枚死图标。
    if msg == WM_TRAY_QUIT {
        PostQuitMessage(0);
        return 0;
    }
    DefWindowProcW(hwnd, msg, w, l)
}

#[repr(C)]
struct Pt {
    x: i32,
    y: i32,
}

#[repr(C)]
struct MinMaxInfo {
    reserved: Pt,
    max_size: Pt,
    max_position: Pt,
    min_track: Pt,
    max_track: Pt,
}

#[repr(C)]
struct WinRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

const WM_GETMINMAXINFO: u32 = 0x0024;
const WM_NCHITTEST: u32 = 0x0084;

#[link(name = "user32")]
extern "system" {
    fn GetWindowRect(hwnd: isize, rect: *mut WinRect) -> i32;
}

unsafe extern "system" fn main_proc(hwnd: isize, msg: u32, w: usize, l: isize) -> isize {
    // 第二个实例广播的那条消息：自己把窗口顶出来
    if msg == relay_msg() {
        show_self(hwnd);
        return 0;
    }
    if msg == WM_CLOSE && !EXITING.load(Ordering::SeqCst) && CLOSE_TO_TRAY.load(Ordering::SeqCst) {
        ShowWindow(hwnd, SW_HIDE);
        return 0;
    }
    // 无边框窗口默认被当成固定尺寸：Slint 建窗时把最小/最大跟踪尺寸钳成同一个值，
    // 于是铺满按钮发多少命令都弹不回去。这里把上下限放开。
    if msg == WM_GETMINMAXINFO {
        let info = l as *mut MinMaxInfo;
        if !info.is_null() {
            (*info).min_track = Pt { x: 1280, y: 800 };
            (*info).max_track = Pt { x: 8192, y: 8192 };
        }
        return 0;
    }
    // 贴边拖拽改尺寸：窗口没有系统边框，自己在四周 6px 内交出对应的非客户区命中码。
    if msg == WM_NCHITTEST {
        let mut pt = Point { x: 0, y: 0 };
        let mut rect = WinRect { left: 0, top: 0, right: 0, bottom: 0 };
        if GetCursorPos(&mut pt) != 0 && GetWindowRect(hwnd, &mut rect) != 0 {
            let edge = 6;
            let left = pt.x - rect.left < edge;
            let right = rect.right - pt.x < edge;
            let top = pt.y - rect.top < edge;
            let bottom = rect.bottom - pt.y < edge;
            let code = match (left, right, top, bottom) {
                (true, _, true, _) => Some(13),      // HTTOPLEFT
                (_, true, true, _) => Some(14),      // HTTOPRIGHT
                (true, _, _, true) => Some(16),      // HTBOTTOMLEFT
                (_, true, _, true) => Some(17),      // HTBOTTOMRIGHT
                (true, _, _, _) => Some(10),         // HTLEFT
                (_, true, _, _) => Some(11),         // HTRIGHT
                (_, _, true, _) => Some(12),         // HTTOP
                (_, _, _, true) => Some(15),         // HTBOTTOM
                _ => None,
            };
            if let Some(code) = code {
                return code;
            }
        }
        return 1; // HTCLIENT
    }
    let prev = OLD_PROC.load(Ordering::SeqCst);
    if prev != 0 {
        return CallWindowProcW(prev, hwnd, msg, w, l);
    }
    DefWindowProcW(hwnd, msg, w, l)
}

/// 单实例：第二个进程把已有窗口顶到前台后自己退出。
/// 返回 true 表示这是第一个实例。
pub fn acquire_single_instance() -> bool {
    // 自检用：同时留一个实例跑界面截图，不影响正在用的那个。
    if std::env::var("OMNI_NO_SINGLE").is_ok() {
        return true;
    }
    unsafe {
        let name = wide("Local\\OmniSweep.SingleInstance.v1");
        let h = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        if GetLastError() == ERROR_ALREADY_EXISTS {
            // 广播一条「出来吧」，不依赖标题和 pid：旧版本实例活着也照样能叫出来
            PostMessageW(HWND_BROADCAST, relay_msg(), 0, 0);
            show_main();
            return false;
        }
        SINGLE_HANDLE.store(h as isize, std::sync::atomic::Ordering::SeqCst);
        true
    }
}

static SINGLE_HANDLE: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);

/// 提权重启前先把锁放开，否则新的（管理员）实例一进来就以为「已经有一个在跑」而退出。
pub fn release_single_instance() {
    let h = SINGLE_HANDLE.swap(0, std::sync::atomic::Ordering::SeqCst);
    if h != 0 {
        #[link(name = "kernel32")]
        extern "system" {
            fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
        }
        unsafe {
            CloseHandle(h as *mut std::ffi::c_void);
        }
    }
}

/// 占位：接口保留，供后续「单实例已释放」时判断。
pub fn single_held() -> bool {
    SINGLE_HANDLE.load(std::sync::atomic::Ordering::SeqCst) != 0
}

/// 起托盘线程：左键打开窗口，右键退出。
pub fn start_tray() {
    std::thread::spawn(|| unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let class = wide("OmniSweepTrayWnd");
        let wc = WndClassW {
            style: 0,
            lpfn_wnd_proc: tray_proc as usize,
            cls_extra: 0,
            wnd_extra: 0,
            instance,
            icon: 0,
            cursor: 0,
            background: 0,
            menu_name: std::ptr::null(),
            class_name: class.as_ptr(),
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            0,
            class.as_ptr(),
            wide("OmniSweepTray").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            instance,
            std::ptr::null_mut(),
        );
        if hwnd == 0 {
            return;
        }

        let mut tip = [0u16; 128];
        for (i, c) in "Dustless · 左键打开，右键菜单"
            .encode_utf16()
            .take(127)
            .enumerate()
        {
            tip[i] = c;
        }
        TRAY_HWND.store(hwnd, Ordering::SeqCst);
        let icon = load_icon();
        let mut data = NotifyIconDataW {
            cb_size: std::mem::size_of::<NotifyIconDataW>() as u32,
            hwnd,
            uid: 1,
            flags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_GUID,
            callback_message: WM_APP + 1,
            icon,
            tip,
            state: 0,
            state_mask: 0,
            info: [0; 256],
            version: 0,
            info_title: [0; 64],
            info_flags: 0,
            guid: TRAY_GUID,
            balloon_icon: 0,
        };
        if Shell_NotifyIconW(NIM_ADD, &data) == 0 {
            return;
        }

        let mut msg = [0u8; 64];
        while GetMessageW(msg.as_mut_ptr(), 0, 0, 0) > 0 {
            TranslateMessage(msg.as_ptr());
            DispatchMessageW(msg.as_ptr());
        }

        Shell_NotifyIconW(NIM_DELETE, &data);
    });
}


/// 内嵌的 ICO：挑 32×32 那一档交给系统缩放，比默认的记事本图标像样。
/// 图形是「甲」——螺旋双鱼，纸底墨鱼，和首页那枚是同一套语汇。
fn load_icon() -> isize {
    const ICO: &[u8] = include_bytes!("../resources/dustless.ico");
    if ICO.len() < 6 {
        return unsafe { LoadIconW(0, 32512 as *const u16) };
    }
    let count = u16::from_le_bytes([ICO[4], ICO[5]]) as usize;
    for index in 0..count {
        let base = 6 + index * 16;
        if base + 16 > ICO.len() {
            break;
        }
        let width = ICO[base];
        let size = u32::from_le_bytes([
            ICO[base + 8],
            ICO[base + 9],
            ICO[base + 10],
            ICO[base + 11],
        ]) as usize;
        let offset = u32::from_le_bytes([
            ICO[base + 12],
            ICO[base + 13],
            ICO[base + 14],
            ICO[base + 15],
        ]) as usize;
        if width != 32 || offset + size > ICO.len() {
            continue;
        }
        let handle = unsafe {
            CreateIconFromResourceEx(
                ICO[offset..].as_ptr(),
                size as u32,
                1,
                0x0003_0000,
                32,
                32,
                0,
            )
        };
        if handle != 0 {
            return handle;
        }
    }
    unsafe { LoadIconW(0, 32512 as *const u16) }
}

const MF_STRING: u32 = 0x0000;
const MF_SEPARATOR: u32 = 0x0800;
const TPM_RIGHTBUTTON: u32 = 0x0002;
const TPM_RETURNCMD: u32 = 0x0100;

const CMD_OPEN: usize = 1;
const CMD_DISK: usize = 2;
const CMD_MOVE: usize = 3;
const CMD_SETTINGS: usize = 4;
const CMD_QUIT: usize = 5;

/// 右键菜单：打开 / 三个常用页 / 退出。
fn show_menu(hwnd: isize) {
    let items: [(&str, usize); 4] = [
        ("打开主界面", CMD_OPEN),
        ("C 盘专清", CMD_DISK),
        ("搬家迁移", CMD_MOVE),
        ("设置", CMD_SETTINGS),
    ];
    let quit = wide("退出");
    let texts: Vec<Vec<u16>> = items.iter().map(|(label, _)| wide(label)).collect();
    unsafe {
        let menu = CreatePopupMenu();
        if menu == 0 {
            return;
        }
        for (index, (_, id)) in items.iter().enumerate() {
            AppendMenuW(menu, MF_STRING, *id, texts[index].as_ptr());
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, std::ptr::null());
        AppendMenuW(menu, MF_STRING, CMD_QUIT, quit.as_ptr());

        let mut point = Point { x: 0, y: 0 };
        GetCursorPos(&mut point);
        SetForegroundWindow(hwnd);
        let picked = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD,
            point.x,
            point.y,
            0,
            hwnd,
            std::ptr::null(),
        );
        DestroyMenu(menu);

        match picked as usize {
            CMD_OPEN => show_main(),
            CMD_QUIT => {
                EXITING.store(true, Ordering::SeqCst);
                let main = main_hwnd();
                if main != 0 {
                    PostMessageW(main, WM_CLOSE, 0, 0);
                }
            }
            other => {
                if let Some(page) = menu_page(other) {
                    crate::request_page(page);
                }
            }
        }
    }
}

/// 托盘菜单项 → 页码。
///
/// 抽成纯函数是为了能被单测钉死。2026-12-26 夜班 GUI 实测：点菜单「设置」跳到了「搬迁」，
/// 原因是这里写的是 `request_page(3)`，而 3 是旧引擎搬迁页、设置页是 5；
/// 「搬家迁移」写的是 2，而 2 是「应用与自定义」、导航条上的搬迁页是 8。
/// 这种「数字对不上号」的错人眼看代码看不出来，只能靠断言。
pub(crate) fn menu_page(cmd: usize) -> Option<i32> {
    match cmd {
        CMD_DISK => Some(crate::PAGE_DISK),
        CMD_MOVE => Some(crate::PAGE_MOVE2),
        CMD_SETTINGS => Some(crate::PAGE_SETTINGS),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{menu_page, CMD_DISK, CMD_MOVE, CMD_OPEN, CMD_QUIT, CMD_SETTINGS};

    #[test]
    fn tray_menu_items_land_on_the_pages_their_labels_promise() {
        // 「C 盘专清」= 文件与空间页
        assert_eq!(menu_page(CMD_DISK), Some(crate::PAGE_DISK));
        // 「搬家迁移」= 导航条上的搬迁页（PAGE_MOVE2=8），不是旧引擎页 3、更不是应用页 2
        assert_eq!(menu_page(CMD_MOVE), Some(crate::PAGE_MOVE2));
        assert_ne!(menu_page(CMD_MOVE), Some(crate::PAGE_MOVE));
        // 「设置」= 设置页 5，不是旧引擎搬迁页 3
        assert_eq!(menu_page(CMD_SETTINGS), Some(crate::PAGE_SETTINGS));
        assert_ne!(menu_page(CMD_SETTINGS), Some(crate::PAGE_MOVE));
        // 打开主界面 / 退出走别的分支，不产生页切
        assert_eq!(menu_page(CMD_OPEN), None);
        assert_eq!(menu_page(CMD_QUIT), None);
    }
}

/// 在主窗口出现后调用（UI 线程）：接管 WM_CLOSE，改成隐藏。

pub fn hook_close_to_tray() {
    let hwnd = main_hwnd();
    if hwnd == 0 {
        return;
    }
    unsafe {
        let prev = SetWindowLongPtrW(hwnd, GWLP_WNDPROC, main_proc as usize as isize);
        if prev != 0 {
            OLD_PROC.store(prev, Ordering::SeqCst);
        }
    }
}

/// 真正退出（从界面里调用）。
pub fn quit() {
    EXITING.store(true, Ordering::SeqCst);
    // 先让托盘线程收工（它会删图标），再关窗口
    let tray = TRAY_HWND.load(Ordering::SeqCst);
    if tray != 0 {
        unsafe {
            PostMessageW(tray, WM_TRAY_QUIT, 0, 0);
        }
    }
    let hwnd = main_hwnd();
    if hwnd != 0 {
        unsafe {
            PostMessageW(hwnd, WM_CLOSE, 0, 0);
        }
    }
}