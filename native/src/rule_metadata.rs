//! Presentation derived from shipped rule names and file definitions, never from measured size.
pub(crate) struct Presentation {
    pub app: String,
    pub title: String,
    pub purpose: &'static str,
    pub summary: &'static str,
    pub impact: &'static str,
}

pub(crate) fn describe(name: &str, section: Option<&str>, keys: &[String]) -> Presentation {
    let name = name.trim_end_matches('*').trim();
    // A section such as Games is a category, not an application identity.
    let browser = section
        .filter(|s| s.ends_with(" Web Browser"))
        .map(|s| s.trim_end_matches(" Web Browser"));
    let labels = [
        (
            "Saved Usernames & Passwords",
            "已保存的账号与密码",
            "账号与网站数据",
            "删除浏览器保存的账号、密码数据库。",
            "可能丢失已保存的账号与密码；建议保留。",
        ),
        (
            "Security & Threat Detection",
            "安全检查与证书数据",
            "需确认的数据",
            "移除规则列出的安全检查、证书和威胁检测文件。",
            "影响尚未完整核实，建议保留；不能保证全部可再生。",
        ),
        (
            "Shopping Insights",
            "购物辅助数据",
            "需确认的数据",
            "移除购物车、优惠券、折扣和包裹跟踪相关本地数据库。",
            "可能丢失本地购物辅助记录；账号影响与重建性待核实。",
        ),
        (
            "Storage Quota Manager",
            "网站存储配额记录",
            "需确认的数据",
            "删除 QuotaManager 数据文件。",
            "对网站离线数据的影响尚待核实，建议保留。",
        ),
        (
            "Web Browsing Cookies",
            "网站 Cookie",
            "账号与网站数据",
            "移除规则指定的网站 Cookie 文件。",
            "可能退出网站登录或丢失网站偏好。",
        ),
        (
            "Web Browsing History",
            "浏览记录",
            "历史与会话",
            "移除规则指定的浏览历史文件。",
            "可能丢失浏览记录；不能保证恢复。",
        ),
        (
            "Web Browsing Session",
            "浏览会话",
            "历史与会话",
            "移除规则指定的浏览会话文件。",
            "可能失去上次打开的标签页与会话恢复信息。",
        ),
        (
            "Web Storage",
            "网站本地数据",
            "账号与网站数据",
            "移除规则指定的网站本地存储。",
            "可能影响网站登录、离线数据和偏好设置。",
        ),
        (
            "Bookmark Backups",
            "书签备份",
            "备份与设置",
            "移除规则指定的书签备份文件。",
            "可能失去书签恢复副本。",
        ),
        (
            "Bookmarks",
            "书签数据",
            "备份与设置",
            "移除规则指定的书签文件。",
            "可能丢失书签；建议保留。",
        ),
        (
            "Download History",
            "下载记录",
            "历史与会话",
            "移除规则指定的下载记录。",
            "可能丢失下载历史；具体文件范围见详情。",
        ),
        (
            "Autofill",
            "表单自动填充",
            "账号与网站数据",
            "移除规则指定的自动填充数据。",
            "可能丢失保存的表单内容。",
        ),
        (
            "Backups",
            "备份文件",
            "备份与设置",
            "移除规则指定的备份文件。",
            "可能失去恢复副本，请先查看范围。",
        ),
        (
            "Crash Reports",
            "崩溃报告",
            "日志与诊断",
            "移除规则指定的崩溃诊断文件。",
            "可能失去故障排查依据。",
        ),
        (
            "Logs",
            "运行日志",
            "日志与诊断",
            "移除规则指定的运行日志。",
            "可能失去故障排查依据。",
        ),
        (
            "Caches",
            "缓存文件",
            "缓存与临时文件",
            "移除规则指定的缓存文件。",
            "缓存通常会重建；具体影响以范围和上游警告为准。",
        ),
        (
            "Cache",
            "缓存文件",
            "缓存与临时文件",
            "移除规则指定的缓存文件。",
            "缓存通常会重建；具体影响以范围和上游警告为准。",
        ),
        (
            "Temporary Files",
            "临时文件",
            "缓存与临时文件",
            "移除规则指定的临时文件。",
            "建议关闭相关应用后操作；仍需核对范围。",
        ),
    ];
    for (suffix, title, purpose, summary, impact) in labels {
        if name == suffix
            || name
                .strip_suffix(suffix)
                .is_some_and(|prefix| prefix.ends_with(' '))
        {
            let prefix = name.strip_suffix(suffix).unwrap_or(name).trim();
            let app = browser.unwrap_or(if prefix.is_empty() { name } else { prefix });
            return Presentation {
                app: app.into(),
                title: title.into(),
                purpose,
                summary,
                impact,
            };
        }
    }
    let mut app = browser.unwrap_or(name).to_string();
    let mut title = "文件数据（需确认）".to_string();
    if let Some(browser) = browser {
        let subject = name.strip_prefix(browser).unwrap_or(name).trim();
        if !subject.is_empty() {
            title = format!("待确认：{subject}");
        }
    } else if name.is_empty() {
        app = "未命名应用".into();
    }
    // Evidence in file definitions may identify the object without claiming it is safe.
    let scope = keys.join("|").to_ascii_lowercase();
    let (purpose, summary, impact) = if scope.contains("cookies") {
        (
            "账号与网站数据",
            "范围包含 Cookie 数据文件。",
            "可能退出网站登录或丢失网站偏好。",
        )
    } else if scope.contains("login data") {
        (
            "账号与网站数据",
            "范围包含保存的登录数据。",
            "可能丢失保存的账号与密码；建议保留。",
        )
    } else if scope.contains("history") {
        (
            "历史与会话",
            "范围包含历史记录文件。",
            "可能丢失历史记录；建议保留。",
        )
    } else {
        (
            "需确认的数据",
            "删除规则列出的文件；用途尚未完整核实。",
            "是否影响登录、设置、历史及能否重建尚未确认，默认保留。",
        )
    };
    Presentation {
        app,
        title,
        purpose,
        summary,
        impact,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn opera_subjects_remain_in_the_correct_application() {
        let p = describe("Opera Shopping Insights *", Some("Opera Web Browser"), &[]);
        assert_eq!(p.app, "Opera");
        assert_eq!(p.title, "购物辅助数据");
        assert!(p.impact.contains("待核实"));
        assert_eq!(
            describe("Opera GX Caches *", Some("Opera GX Web Browser"), &[]).app,
            "Opera GX"
        );
    }
    #[test]
    fn generic_category_is_not_used_as_an_application() {
        let p = describe("Example Game *", Some("Games"), &[]);
        assert_eq!(p.app, "Example Game");
        assert_eq!(p.purpose, "需确认的数据");
    }
}
