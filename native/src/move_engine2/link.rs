// 建/删 junction。上游用 cmd /c mklink /J，命令行会被中文路径、空格、
// 特殊字符咬，而且 cmd 是个子进程，失败信息还得靠解析 stdout。
// 这里直接 DeviceIoControl(FSCTL_SET_REPARSE_POINT) 写重解析点，不经过 shell。
//
// junction 与 symlink 的区别：junction 只能指向本机路径，不需要管理员权限，
// 跨卷有效——搬迁要的正好是这个。

use std::path::Path;

use crate::health::util;

#[link(name = "kernel32")]
extern "system" {
    fn CreateFileW(
        path: *const u16,
        access: u32,
        share: u32,
        security: *mut std::ffi::c_void,
        disposition: u32,
        flags: u32,
        template: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn DeviceIoControl(
        handle: *mut std::ffi::c_void,
        code: u32,
        in_buf: *mut std::ffi::c_void,
        in_size: u32,
        out_buf: *mut std::ffi::c_void,
        out_size: u32,
        returned: *mut u32,
        overlapped: *mut std::ffi::c_void,
    ) -> i32;
    fn RemoveDirectoryW(path: *const u16) -> i32;
    fn GetLastError() -> u32;
}

const FSCTL_SET_REPARSE_POINT: u32 = 0x0009_00A4;
const FSCTL_DELETE_REPARSE_POINT: u32 = 0x0009_00AC;
const IO_REPARSE_TAG_MOUNT_POINT: u32 = 0xA000_0003;
const GENERIC_WRITE: u32 = 0x4000_0000;
const GENERIC_READ: u32 = 0x8000_0000;
const OPEN_EXISTING: u32 = 3;
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;

fn open_dir(path: &Path, access: u32, reparse: bool) -> Option<*mut std::ffi::c_void> {
    let handle = unsafe {
        CreateFileW(
            util::wide(&util::long_path(path).to_string_lossy()).as_ptr(),
            access,
            0,
            std::ptr::null_mut(),
            OPEN_EXISTING,
            if reparse { FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT } else { FILE_FLAG_BACKUP_SEMANTICS },
            std::ptr::null_mut(),
        )
    };
    if handle.is_null() || handle as isize == -1 {
        None
    } else {
        Some(handle)
    }
}

/// 在 link_path 建一个指向 target 的 junction。link_path 必须已存在且是空目录
/// （或者由调用方先建好）。
pub fn create_junction(link_path: &Path, target: &Path) -> Result<(), String> {
    if !util::is_dir(link_path) {
        return Err(format!("建指针失败：{} 不是目录", link_path.display()));
    }
    if !util::is_dir(target) {
        return Err(format!("建指针失败：目标 {} 不存在", target.display()));
    }
    // 已有重解析点就别再写，避免把别人的链接盖掉
    if util::is_reparse(link_path) {
        return Err(format!("{} 已经是重解析点，拒绝覆盖", link_path.display()));
    }
    // 替身名必须是 \??\ 前缀 + 不带 \\?\ 的普通路径。
    // util::long_path 已经加了 \\?\，这里必须剥掉，否则会拼成 \??\?\E:\... 这种非法名字
    // （DeviceIoControl 返回 4392，看起来像「不是重解析点」，实际是名字写坏了）。
    let mut target_text = util::long_path(target).to_string_lossy().into_owned();
    if let Some(stripped) = target_text.strip_prefix(r"\\?\") {
        target_text = stripped.to_string();
    }
    let substitute = format!("\\??\\{target_text}");
    let print = target_text.clone();
    // 重解析点缓冲区的实际格式（用 mklink 建 junction 再 FSCTL_GET_REPARSE_POINT 读回来测的）：
    //   subLen   = 替身名字节数（不含结尾 NUL）
    //   printOff = subLen + 2            —— 替身名后面那个 NUL 不参与对齐
    //   printLen = 打印名字节数
    //   dlen     = 8 + printOff + printLen + 2
    // 也就是说两个名字都必须带着结尾的 NUL 落进缓冲区，NUL 也计入长度。
    // 少了结尾 NUL、或把 printOff 按 4 字节对齐，DeviceIoControl 就返回 4392
    //「重解析点缓冲区数据无效」——这个错误会随名字长度的奇偶时好时坏，很容易被误判成随机失败。
    let sub_bytes = substitute.encode_utf16().count() * 2;
    let print_bytes = print.encode_utf16().count() * 2;
    let print_off = sub_bytes + 2;
    let data_len = 8 + print_off + print_bytes + 2;
    let total = 8 + data_len;

    let mut buf = vec![0u8; total];
    buf[0..4].copy_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
    buf[4..6].copy_from_slice(&(data_len as u16).to_le_bytes());
    buf[6..8].copy_from_slice(&0u16.to_le_bytes());
    // MountPointReparseBuffer：SubstituteNameOffset/Length、PrintNameOffset/Length
    buf[8..10].copy_from_slice(&0u16.to_le_bytes());
    buf[10..12].copy_from_slice(&(sub_bytes as u16).to_le_bytes());
    buf[12..14].copy_from_slice(&(print_off as u16).to_le_bytes());
    buf[14..16].copy_from_slice(&(print_bytes as u16).to_le_bytes());
    let mut offset = 16;
    for ch in substitute.encode_utf16() {
        buf[offset..offset + 2].copy_from_slice(&ch.to_le_bytes());
        offset += 2;
    }
    offset = 16 + print_off;
    for ch in print.encode_utf16() {
        buf[offset..offset + 2].copy_from_slice(&ch.to_le_bytes());
        offset += 2;
    }

    let Some(handle) = open_dir(link_path, GENERIC_WRITE | GENERIC_READ, false) else {
        return Err(format!("打开 {} 失败（可能无权限）", link_path.display()));
    };
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            handle,
            FSCTL_SET_REPARSE_POINT,
            buf.as_mut_ptr() as *mut std::ffi::c_void,
            buf.len() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
            std::ptr::null_mut(),
        )
    } != 0;
    let err = unsafe { GetLastError() };
    util::close_handle(handle);
    if !ok {
        return Err(format!(
            "写重解析点失败：{}（Win32 {}）",
            link_path.display(),
            err
        ));
    }
    // 写完要确认真的指对了
    match util::link_target(link_path) {
        Some(t) if util::same_path(&t, target) => Ok(()),
        Some(t) => Err(format!(
            "重解析点写好了但指向不对：{} → {}（期望 {}）",
            link_path.display(),
            t.display(),
            target.display()
        )),
        None => Err(format!("重解析点写入后读不回来：{}", link_path.display())),
    }
}

/// 拆掉链接，但不动它指向的内容。
/// 先 FSCTL_DELETE_REPARSE_POINT 清掉重解析属性，再 RemoveDirectoryW 删空目录；
/// 这样万一脚本写错，也不会把目标目录整棵删掉。
pub fn remove_junction(link_path: &Path) -> Result<(), String> {
    if !util::exists(link_path) {
        return Ok(());
    }
    if !util::is_reparse(link_path) {
        return Err(format!("{} 不是链接，拒绝按链接删除", link_path.display()));
    }
    if let Some(handle) = open_dir(link_path, GENERIC_WRITE | GENERIC_READ, true) {
        let mut returned = 0u32;
        let mut buf = vec![0u8; 24];
        buf[0..4].copy_from_slice(&IO_REPARSE_TAG_MOUNT_POINT.to_le_bytes());
        unsafe {
            DeviceIoControl(
                handle,
                FSCTL_DELETE_REPARSE_POINT,
                buf.as_mut_ptr() as *mut std::ffi::c_void,
                buf.len() as u32,
                std::ptr::null_mut(),
                0,
                &mut returned,
                std::ptr::null_mut(),
            )
        };
        util::close_handle(handle);
    }
    let ok = unsafe { RemoveDirectoryW(util::wide(&util::long_path(link_path).to_string_lossy()).as_ptr()) } != 0;
    if ok || !util::exists(link_path) {
        Ok(())
    } else {
        Err(format!("链接拆不掉：{}", link_path.display()))
    }
}

/// 这个目录是不是我们建的 junction（指向 target_root 之下的东西）。
pub fn is_junction_to(path: &Path, target: &Path) -> bool {
    util::is_reparse(path) && util::link_target(path).is_some_and(|t| util::same_path(&t, target))
}
