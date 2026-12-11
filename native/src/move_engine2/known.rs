// 默认目录（桌面/下载/音乐/图片/视频/文档）搬迁：走 SHSetKnownFolderPath，不用 junction。
//
// 为什么不用 junction：这些目录是「用户的文件夹」，程序通过 Known Folder API 取路径。
// 给 C:\Users\x\Desktop 建个 junction 只是骗过按路径访问的程序，Known Folder 仍然返回
// 老路径；而 SHSetKnownFolderPath 是把这个路径本身改掉，所有走 API 的程序（包括
// 文件对话框、保存对话框）跟着一起改，行为一致。
//
// 顺序（不能换）：复制 → 校验 → 指过去 → SHChangeNotify → 再删旧。
// 先删旧再指过去，中途失败就是「文件没了、路径还指着空目录」。
//
// OneDrive：如果 Desktop 被 OneDrive 备份接管，User Shell Folders 里的值是
// %OneDrive%\Desktop 之类。这种情况直接拒绝——搬一个正被云同步的目录，
// 同步客户端会在旧位置重建目录并继续上传，结果是两份文件互相覆盖。

use std::path::{Path, PathBuf};

use serde::Serialize;
use winreg::enums::*;
use winreg::RegKey;

use crate::health::util;

#[repr(C)]
#[derive(Debug, Clone, Copy)]
pub struct Guid {
    d1: u32,
    d2: u16,
    d3: u16,
    d4: [u8; 8],
}

const fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> Guid {
    Guid { d1, d2, d3, d4 }
}

#[link(name = "shell32")]
extern "system" {
    fn SHSetKnownFolderPath(folder: *const Guid, flags: u32, token: *mut std::ffi::c_void, path: *const u16) -> i32;
    fn SHGetKnownFolderPath(
        folder: *const Guid,
        flags: u32,
        token: *mut std::ffi::c_void,
        path: *mut *mut u16,
    ) -> i32;
    fn SHChangeNotify(event: i32, flags: u32, item1: *const std::ffi::c_void, item2: *const std::ffi::c_void);
}

#[link(name = "ole32")]
extern "system" {
    fn CoTaskMemFree(p: *mut std::ffi::c_void);
}

const SHCNE_UPDATEDIR: i32 = 0x0000_1000;
const SHCNF_PATHW: u32 = 0x0005;

#[derive(Debug, Clone, Serialize)]
pub struct KnownFolder {
    pub id: &'static str,
    pub name: &'static str,
    #[serde(skip)]
    pub guid: Guid,
}

pub const FOLDERS: &[KnownFolder] = &[
    KnownFolder {
        id: "desktop",
        name: "桌面",
        guid: guid(0xB4BFCC3A, 0xDB2C, 0x424C, [0xB0, 0x29, 0x7F, 0xE9, 0x9A, 0x87, 0xC6, 0x41]),
    },
    KnownFolder {
        id: "downloads",
        name: "下载",
        guid: guid(0x374DE290, 0x123F, 0x4565, [0x91, 0x64, 0x39, 0xC4, 0x92, 0x5E, 0x46, 0x7B]),
    },
    KnownFolder {
        id: "music",
        name: "音乐",
        guid: guid(0x4BD8D571, 0x6D19, 0x48D3, [0xBE, 0x97, 0x42, 0x22, 0x20, 0x08, 0x0E, 0x43]),
    },
    KnownFolder {
        id: "pictures",
        name: "图片",
        guid: guid(0x33E28130, 0x4E1E, 0x4676, [0x83, 0x5A, 0x98, 0x39, 0x5C, 0x3B, 0xC3, 0xBB]),
    },
    KnownFolder {
        id: "videos",
        name: "视频",
        guid: guid(0x18989B1D, 0x99B5, 0x455B, [0x84, 0x1C, 0xAB, 0x7C, 0x74, 0xE4, 0xDD, 0xFC]),
    },
    KnownFolder {
        id: "documents",
        name: "文档",
        guid: guid(0xFDD39AD0, 0x238F, 0x46AF, [0xAD, 0xB4, 0x6C, 0x85, 0x48, 0x03, 0x69, 0xC7]),
    },
];

pub fn find(id: &str) -> Option<&'static KnownFolder> {
    FOLDERS.iter().find(|f| f.id.eq_ignore_ascii_case(id))
}

pub fn current_path(folder: &KnownFolder) -> Option<PathBuf> {
    let mut out: *mut u16 = std::ptr::null_mut();
    let code = unsafe { SHGetKnownFolderPath(&folder.guid, 0, std::ptr::null_mut(), &mut out) };
    if code != 0 || out.is_null() {
        return None;
    }
    let text = unsafe { read_wide(out) };
    unsafe { CoTaskMemFree(out as *mut std::ffi::c_void) };
    Some(PathBuf::from(text))
}

unsafe fn read_wide(ptr: *const u16) -> String {
    let mut len = 0usize;
    while *ptr.add(len) != 0 && len < 32768 {
        len += 1;
    }
    String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len))
}

/// 把 Known Folder 指到新路径。这一步才是真正生效的「搬家」。
pub fn point_to(folder: &KnownFolder, path: &Path) -> Result<(), String> {
    let wide = util::wide(&util::long_path(path).to_string_lossy());
    let code = unsafe { SHSetKnownFolderPath(&folder.guid, 0, std::ptr::null_mut(), wide.as_ptr()) };
    if code != 0 {
        return Err(format!(
            "SHSetKnownFolderPath 失败（HRESULT 0x{code:08X}）：{}。可能需要管理员，或这个文件夹被策略锁定。",
            folder.name
        ));
    }
    let wide_path = util::wide(&util::long_path(path).to_string_lossy());
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEDIR,
            SHCNF_PATHW,
            wide_path.as_ptr() as *const std::ffi::c_void,
            std::ptr::null(),
        );
    }
    // 立刻回读一次，确认注册表/API 都改过来了
    if let Some(now) = current_path(folder) {
        if now != path {
            return Err(format!(
                "路径已写入但回读不一致：{} vs {}",
                now.display(),
                path.display()
            ));
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Serialize)]
pub struct OneDriveVerdict {
    pub redirected: bool,
    pub detail: String,
}

/// Desktop 是否被 OneDrive 接管。命中就拒绝，不代用户关同步。
pub fn desktop_onedrive() -> OneDriveVerdict {
    let mut detail = String::new();
    let mut redirected = false;
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        let Ok(key) = RegKey::predef(hive)
            .open_subkey_with_flags(
                r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders",
                KEY_READ,
            )
        else {
            continue;
        };
        if let Some(value) = util::reg_text(&key, "Desktop") {
            let lower = value.to_lowercase();
            if lower.contains("onedrive") || lower.contains("%onedrive%") {
                redirected = true;
                detail = format!("{} 的 Desktop 值指向 OneDrive：{value}", if hive == HKEY_CURRENT_USER { "HKCU" } else { "HKLM" });
            }
        }
    }
    if !redirected {
        // 再看一眼 OneDrive 自己的配置文件里有没有把 Desktop 加进备份
        if let Ok(text) = std::fs::read_to_string(
            PathBuf::from(std::env::var("LOCALAPPDATA").unwrap_or_default())
                .join("Microsoft")
                .join("OneDrive")
                .join("settings")
                .join("Personal")
                .join("Desktop.ini"),
        ) {
            if text.to_lowercase().contains("desktop") {
                detail = "OneDrive 个人设置里有 Desktop 备份痕迹".into();
                redirected = true;
            }
        }
    }
    OneDriveVerdict { redirected, detail }
}

/// 公共桌面是否有内容——搬桌面时要提醒用户，公共桌面的东西搬不走也不会跟着走。
pub fn public_desktop_items() -> u64 {
    let path = PathBuf::from(r"C:\Users\Public\Desktop");
    let Ok(entries) = std::fs::read_dir(util::long_path(&path)) else {
        return 0;
    };
    entries.flatten().count() as u64
}
