// 最小 .lnk 解析（MS-SHLLINK）。只取目标路径，不做 COM 调用，
// 这样无管理员、无 GUI 线程也能跑。
// 规则：只认 Unicode 段；只有纯 ASCII 的 ANSI 段才采用。
// 其余一律返回 None —— 解不出来就报「无法解析」，绝不猜成失效。

use std::path::PathBuf;

const CLSID: [u8; 16] = [
    0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
];

const FLAG_HAS_TARGET_ID_LIST: u32 = 1 << 0;
const FLAG_HAS_LINK_INFO: u32 = 1 << 1;

pub struct LinkFacts {
    pub target: Option<PathBuf>,
    /// 解析失败的原因，用于 evidence
    pub note: String,
}

fn u16_at(bytes: &[u8], at: usize) -> Option<u16> {
    bytes.get(at..at + 2).map(|s| u16::from_le_bytes([s[0], s[1]]))
}

fn u32_at(bytes: &[u8], at: usize) -> Option<u32> {
    bytes
        .get(at..at + 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn utf16_at(bytes: &[u8], at: usize, units: usize) -> Option<String> {
    let slice = bytes.get(at..at + units * 2)?;
    let raw: Vec<u16> = slice
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let text: String = String::from_utf16(&raw).ok()?;
    let text = text.trim_matches('\0').to_string();
    (!text.is_empty()).then_some(text)
}

/// ANSI 段：只有整段都是 ASCII 才敢用，否则返回 None（不猜代码页）。
fn ascii_z(bytes: &[u8], at: usize) -> Option<String> {
    let rest = bytes.get(at..)?;
    let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
    let slice = &rest[..end];
    if slice.is_empty() || slice.iter().any(|b| *b >= 0x80) {
        return None;
    }
    Some(String::from_utf8_lossy(slice).into_owned())
}

pub fn parse(bytes: &[u8]) -> LinkFacts {
    let mut facts = LinkFacts {
        target: None,
        note: String::new(),
    };
    if bytes.len() < 76 || u32_at(bytes, 0) != Some(0x4C) {
        facts.note = "不是 .lnk（头长度不符）".into();
        return facts;
    }
    if bytes[4..20] != CLSID {
        facts.note = "不是 .lnk（CLSID 不符）".into();
        return facts;
    }
    let flags = u32_at(bytes, 20).unwrap_or(0);
    let mut pos = 76usize;

    if flags & FLAG_HAS_TARGET_ID_LIST != 0 {
        let Some(size) = u16_at(bytes, pos) else {
            facts.note = "IDList 长度段截断".into();
            return facts;
        };
        pos += 2 + size as usize;
    }

    if flags & FLAG_HAS_LINK_INFO == 0 {
        facts.note = "没有 LinkInfo 段（可能指向 shell 项，不是文件路径）".into();
        return facts;
    }

    let Some(li_size) = u32_at(bytes, pos) else {
        facts.note = "LinkInfo 段截断".into();
        return facts;
    };
    if li_size < 0x1C || pos + li_size as usize > bytes.len() {
        facts.note = "LinkInfo 长度非法".into();
        return facts;
    }
    let li = pos;
    let hdr = u32_at(bytes, li + 4).unwrap_or(0x1C);
    let li_flags = u32_at(bytes, li + 8).unwrap_or(0);
    if li_flags & 1 == 0 {
        facts.note = "LinkInfo 指向网络位置".into();
        return facts;
    }

    let local_off = u32_at(bytes, li + 16).unwrap_or(0) as usize;
    let suffix_off = u32_at(bytes, li + 24).unwrap_or(0) as usize;
    let uni_local = (hdr >= 0x24)
        .then(|| u32_at(bytes, li + 28).unwrap_or(0) as usize)
        .filter(|v| *v != 0);
    let uni_suffix = (hdr >= 0x24)
        .then(|| u32_at(bytes, li + 32).unwrap_or(0) as usize)
        .filter(|v| *v != 0);

    let mut base: Option<String> = None;
    let mut leaf: Option<String> = None;
    if let Some(off) = uni_local {
        if off != 0 && off < li_size as usize {
            let units = (li_size as usize - off) / 2;
            base = utf16_at(bytes, li + off, units).map(|s| s.trim_matches('\0').to_string());
        }
    }
    if let Some(off) = uni_suffix {
        if off != 0 && off < li_size as usize {
            let units = (li_size as usize - off) / 2;
            leaf = utf16_at(bytes, li + off, units).map(|s| s.trim_matches('\0').to_string());
        }
    }
    if base.is_none() && local_off != 0 && local_off < li_size as usize {
        base = ascii_z(bytes, li + local_off);
    }
    if leaf.is_none() && suffix_off != 0 && suffix_off < li_size as usize {
        leaf = ascii_z(bytes, li + suffix_off);
    }

    match base {
        Some(base) => {
            let mut full = base;
            if let Some(leaf) = leaf {
                if !leaf.is_empty() && !full.ends_with('\\') && !leaf.starts_with('\\') {
                    full.push('\\');
                }
                full.push_str(&leaf);
            }
            facts.target = Some(PathBuf::from(full));
        }
        None => facts.note = "LinkInfo 里没有可解出的本地路径".into(),
    }
    facts
}

pub fn resolve(path: &std::path::Path) -> LinkFacts {
    match std::fs::read(path) {
        Ok(bytes) => parse(&bytes),
        Err(e) => LinkFacts {
            target: None,
            note: format!("读取失败: {e}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn build_lnk(unicode_path: &str) -> Vec<u8> {
        // 手工拼一个只有 LinkInfo 的 lnk：头 76 + LinkInfo（0x24 头 + 路径）
        let units: Vec<u16> = unicode_path.encode_utf16().collect();
        let path_bytes = units.len() * 2 + 2;
        // LinkInfo: 0x24 header + localbase(unicode) + suffix(unicode)
        let local_off = 0x24usize;
        let suffix_off = local_off + path_bytes;
        let li_size = suffix_off + 2;
        let mut li = Vec::new();
        li.extend_from_slice(&(li_size as u32).to_le_bytes());
        li.extend_from_slice(&0x24u32.to_le_bytes());
        li.extend_from_slice(&1u32.to_le_bytes());
        li.extend_from_slice(&0u32.to_le_bytes()); // VolumeIDOffset
        li.extend_from_slice(&0u32.to_le_bytes()); // LocalBasePathOffset(ANSI)
        li.extend_from_slice(&0u32.to_le_bytes()); // CommonNetworkRelativeLinkOffset
        li.extend_from_slice(&0u32.to_le_bytes()); // CommonPathSuffixOffset(ANSI)
        li.extend_from_slice(&(local_off as u32).to_le_bytes());
        li.extend_from_slice(&(suffix_off as u32).to_le_bytes());
        for unit in &units {
            li.extend_from_slice(&unit.to_le_bytes());
        }
        li.extend_from_slice(&0u16.to_le_bytes());
        li.extend_from_slice(&0u16.to_le_bytes());

        let mut out = Vec::new();
        out.extend_from_slice(&0x4Cu32.to_le_bytes());
        out.extend_from_slice(&CLSID);
        out.extend_from_slice(&FLAG_HAS_LINK_INFO.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes()); // FileAttributes
        out.extend_from_slice(&[0u8; 24]); // times
        out.extend_from_slice(&0u32.to_le_bytes()); // FileSize
        out.extend_from_slice(&0u32.to_le_bytes()); // IconIndex
        out.extend_from_slice(&0u32.to_le_bytes()); // ShowCommand
        out.extend_from_slice(&0u16.to_le_bytes()); // HotKey
        out.extend_from_slice(&0u16.to_le_bytes()); // Reserved1
        out.extend_from_slice(&0u32.to_le_bytes()); // Reserved2
        out.extend_from_slice(&0u32.to_le_bytes()); // Reserved3
        assert_eq!(out.len(), 76);
        out.extend_from_slice(&li);
        out
    }

    #[test]
    fn reads_unicode_target_with_chinese() {
        let lnk = build_lnk(r"C:\程序 目录\测试.exe");
        let facts = parse(&lnk);
        assert_eq!(facts.target.unwrap().to_string_lossy(), r"C:\程序 目录\测试.exe");
    }

    #[test]
    fn rejects_truncated_file() {
        let facts = parse(&[0x4C, 0, 0, 0]);
        assert!(facts.target.is_none());
        assert!(!facts.note.is_empty());
    }

    #[test]
    fn rejects_non_ascii_ansi_without_guessing() {
        // 构造只有 ANSI 段且含 0x80+ 字节的 LinkInfo → 必须解不出
        let mut lnk = build_lnk(r"C:\a.exe");
        // 把 li_size 头改成 0x1C，并写入含中文的 ANSI 段
        let li = 76usize;
        let mut li_bytes = Vec::new();
        li_bytes.extend_from_slice(&0x20u32.to_le_bytes());
        li_bytes.extend_from_slice(&0x1Cu32.to_le_bytes());
        li_bytes.extend_from_slice(&1u32.to_le_bytes());
        li_bytes.extend_from_slice(&0u32.to_le_bytes());
        li_bytes.extend_from_slice(&0x1Cu32.to_le_bytes());
        li_bytes.extend_from_slice(&0u32.to_le_bytes());
        li_bytes.extend_from_slice(&0u32.to_le_bytes());
        li_bytes.extend_from_slice(&[0xB3, 0xCC, 0x00]);
        lnk.truncate(li);
        lnk.extend_from_slice(&li_bytes);
        let facts = parse(&lnk);
        assert!(facts.target.is_none());
    }
}
