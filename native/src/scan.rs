//! 目录批量枚举。
//!
//! `std::fs::read_dir` 每条目录项之后还要再走一次 `symlink_metadata` 才拿到大小，
//! 一个文件两次系统调用，而且每次都要重新解析一遍路径。这里换成
//! `NtQueryDirectoryFile` + `FileIdBothDirectoryInformation`：一次 64 KB 调用
//! 取回几十到几百条，每条自带文件大小、属性、修改时间。
//!
//! v0.17.0 基线：Temp 26530 个文件 9.78 s（2712 件/秒），
//! System32 20020 个文件 9.80 s（2042 件/秒）。瓶颈在系统调用次数，不在算法。

use std::ffi::c_void;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;

type Handle = *mut c_void;
const INVALID_HANDLE_VALUE: Handle = -1isize as Handle;

const FILE_LIST_DIRECTORY: u32 = 0x0000_0001;
const SYNCHRONIZE: u32 = 0x0010_0000;
const FILE_SHARE_ALL: u32 = 0x0000_0007;
const OPEN_EXISTING: u32 = 3;
/// 打开目录必须带，否则 CreateFileW 直接返回「拒绝访问」。
const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;

const FILE_ID_BOTH_DIR_INFORMATION: u32 = 37;

pub const ATTR_DIRECTORY: u32 = 0x0000_0010;
pub const ATTR_REPARSE_POINT: u32 = 0x0000_0400;

/// 64 KB 是 `RtlCopyMemory` 友好的体积，一次能装 300～800 条普通长度的目录项。
const BUF_BYTES: usize = 64 * 1024;

/// `FILE_ID_BOTH_DIR_INFORMATION` 的字段偏移，64 位布局。
const OFF_NEXT: usize = 0;
const OFF_ENDOFFILE: usize = 40;
const OFF_ATTRS: usize = 56;
const OFF_NAME_LEN: usize = 60;
const OFF_NAME: usize = 104;

#[repr(C)]
struct IoStatusBlock {
    status: usize,
    information: usize,
}

unsafe extern "system" {
    fn NtQueryDirectoryFile(
        file_handle: Handle,
        event: Handle,
        apc_routine: usize,
        apc_context: usize,
        io_status_block: *mut IoStatusBlock,
        file_information: *mut c_void,
        length: u32,
        file_information_class: u32,
        return_single_entry: u8,
        file_name: usize,
        restart_scan: u8,
    ) -> i32;

    fn RtlNtStatusToDosError(status: i32) -> u32;
}

unsafe extern "system" {
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        security: usize,
        disposition: u32,
        flags: u32,
        template: Handle,
    ) -> Handle;

    fn CloseHandle(handle: Handle) -> i32;
}

struct HandleGuard(Handle);

impl Drop for HandleGuard {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

/// 一律走 `\\?\` 前缀：清理目标里存在超过 260 字符的路径，走 ANSI 解析会直接失败。
fn to_wide(path: &Path) -> io::Result<Vec<u16>> {
    if !path.is_absolute() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "scan needs an absolute path",
        ));
    }
    let raw: Vec<u16> = path.as_os_str().encode_wide().collect();
    let mut out = Vec::with_capacity(raw.len() + 8);
    let already = raw.len() >= 4 && raw[0] == 92 && raw[1] == 92 && raw[2] == 63 && raw[3] == 92;
    if already {
        out.extend_from_slice(&raw);
    } else if raw.len() >= 2 && raw[0] == 92 && raw[1] == 92 {
        // \\server\share → \\?\UNC\server\share
        out.extend_from_slice(&[92, 92, 63, 92, 85, 78, 67, 92]);
        out.extend_from_slice(&raw[2..]);
    } else {
        out.extend_from_slice(&[92, 92, 63, 92]);
        out.extend_from_slice(&raw);
    }
    out.push(0);
    Ok(out)
}

/// 枚举一个目录的全部直接子项。`visit` 收到 (文件名 UTF-16, 文件属性, 文件大小)。
/// 不跟随重解析点——属性里带 `ATTR_REPARSE_POINT` 的项由调用方决定怎么处理。
pub fn for_each_entry<F>(dir: &Path, mut visit: F) -> io::Result<()>
where
    F: FnMut(&[u16], u32, u64),
{
    let wide = to_wide(dir)?;
    let handle = unsafe {
        CreateFileW(
            wide.as_ptr(),
            FILE_LIST_DIRECTORY | SYNCHRONIZE,
            FILE_SHARE_ALL,
            0,
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            std::ptr::null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    let _guard = HandleGuard(handle);

    // 用 u16 缓冲而不是 u8：文件名切片天然 2 字节对齐，可以直接当 &[u16] 交给调用方。
    let mut buf: Vec<u16> = vec![0; BUF_BYTES / 2];
    let ptr = buf.as_mut_ptr() as *mut c_void;
    let mut restart: u8 = 1;

    loop {
        let mut iosb = IoStatusBlock {
            status: 0,
            information: 0,
        };
        let status = unsafe {
            NtQueryDirectoryFile(
                handle,
                std::ptr::null_mut(),
                0,
                0,
                &mut iosb,
                ptr,
                BUF_BYTES as u32,
                FILE_ID_BOTH_DIR_INFORMATION,
                0,
                0,
                restart,
            )
        };
        restart = 0;

        let code = status as u32;
        // 0 = 最后一批；0x103 (PENDING) / 0x80000005 (BUFFER_OVERFLOW) = 还有更多。
        if code != 0 && code != 0x103 && code != 0x8000_0005 {
            if code == 0x8000_0006 {
                return Ok(()); // STATUS_NO_MORE_FILES
            }
            let win = unsafe { RtlNtStatusToDosError(status) };
            return Err(io::Error::from_raw_os_error(win as i32));
        }

        let used = iosb.information.min(buf.len() * 2);
        if used == 0 {
            return Ok(());
        }

        // SAFETY: buf 是 2 字节对齐的 u16 数组，按字节视图读不会越界（used 已 clamp）。
        let bytes: &[u8] =
            unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, buf.len() * 2) };

        let mut off = 0usize;
        while off + OFF_NAME <= used {
            let next =
                u32::from_le_bytes(bytes[off + OFF_NEXT..off + OFF_NEXT + 4].try_into().unwrap())
                    as usize;
            let attrs = u32::from_le_bytes(
                bytes[off + OFF_ATTRS..off + OFF_ATTRS + 4]
                    .try_into()
                    .unwrap(),
            );
            let size = u64::from_le_bytes(
                bytes[off + OFF_ENDOFFILE..off + OFF_ENDOFFILE + 8]
                    .try_into()
                    .unwrap(),
            );
            let name_len = u32::from_le_bytes(
                bytes[off + OFF_NAME_LEN..off + OFF_NAME_LEN + 4]
                    .try_into()
                    .unwrap(),
            ) as usize;

            // "." 和 ".." 不会出现，但内核偶尔会塞进 0 长度的占位项，跳过。
            if name_len >= 2 && off + OFF_NAME + name_len <= used {
                // SAFETY: 同上，off + OFF_NAME 是 8 的倍数，name_len 是偶数。
                let name: &[u16] = unsafe {
                    std::slice::from_raw_parts(
                        bytes.as_ptr().add(off + OFF_NAME) as *const u16,
                        name_len / 2,
                    )
                };
                visit(name, attrs, size);
            }

            if next == 0 {
                break;
            }
            off += next;
        }

        // 注意：同步调用下 STATUS_SUCCESS 只表示「这一趟把缓冲区填了」，不代表枚举结束。
        // 之前把 0 当成结束，导致一个缓冲区装不下的目录（约 480 项以后）被整段截断，
        // 大目录只清前几百个文件。结束只有 STATUS_NO_MORE_FILES 一种。
    }
}

/// 目录枚举自检：跑一遍给定目录，报条目数与耗时。
/// `cargo test --release bench_scan -- --ignored --nocapture`
#[cfg(test)]
mod bench {
    use super::*;
    use std::os::windows::ffi::OsStringExt;

    #[test]
    #[ignore]
    fn bench_scan_temp() {
        let target = std::env::temp_dir();
        let started = std::time::Instant::now();
        let mut entries = 0usize;
        let mut dirs = 0usize;
        let mut bytes = 0u64;
        let mut stack = vec![target.clone()];
        while let Some(dir) = stack.pop() {
            let _ = for_each_entry(&dir, |name, attrs, size| {
                entries += 1;
                if attrs & ATTR_DIRECTORY != 0 {
                    dirs += 1;
                    if attrs & ATTR_REPARSE_POINT == 0 {
                        let mut child = dir.clone();
                        child.push(std::ffi::OsString::from_wide(name));
                        stack.push(child);
                    }
                } else {
                    bytes += size;
                }
            });
        }
        let elapsed = started.elapsed();
        println!(
            "scan {}: {} entries ({} dirs) · {} B · {:?} · {:.0} entries/s",
            target.display(),
            entries,
            dirs,
            bytes,
            elapsed,
            entries as f64 / elapsed.as_secs_f64()
        );
    }
}