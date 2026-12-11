// 体检结果的数据形状。字段名与 export 里的 JSON 一致，外部工具直接认这个。

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Risk {
    /// 纯读取、只清可再生垃圾，做完不影响任何登录态与软件
    Safe,
    /// 会改用户环境（PATH、自启、回收站），要问一句
    Confirm,
    /// 永不可自动：动了就是不可逆的损失，只能提示人工处理
    Never,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Policy {
    Auto,
    Ask,
    Off,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Ok,
    Warn,
    Bad,
    Unknown,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Ok => "ok",
            Status::Warn => "warn",
            Status::Bad => "bad",
            Status::Unknown => "unknown",
        }
    }
}

impl Risk {
    pub fn as_str(self) -> &'static str {
        match self {
            Risk::Safe => "safe",
            Risk::Confirm => "confirm",
            Risk::Never => "never",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Risk::Safe => "安全",
            Risk::Confirm => "需确认",
            Risk::Never => "禁止自动",
        }
    }
}

impl Policy {
    pub fn as_str(self) -> &'static str {
        match self {
            Policy::Auto => "auto",
            Policy::Ask => "ask",
            Policy::Off => "off",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Policy::Auto => "自动",
            Policy::Ask => "询问",
            Policy::Off => "关闭",
        }
    }

    pub fn parse(text: &str) -> Option<Policy> {
        match text.trim().to_ascii_lowercase().as_str() {
            "auto" | "自动" => Some(Policy::Auto),
            "ask" | "询问" => Some(Policy::Ask),
            "off" | "关闭" => Some(Policy::Off),
            _ => None,
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Evidence {
    /// file / dir / registry / volume / process / service / task / command / db
    pub kind: String,
    /// 具体路径或注册表键
    pub target: String,
    /// 字节数、条数、状态，必须可核对
    pub detail: String,
}

impl Evidence {
    pub fn new(kind: &str, target: impl Into<String>, detail: impl Into<String>) -> Self {
        Evidence {
            kind: kind.to_string(),
            target: target.into(),
            detail: detail.into(),
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Fix {
    /// delete_dir / delete_file / empty_recycle / reg_delete / reg_set / reset_path / manual
    pub kind: String,
    pub target: String,
    /// 原样展示给用户：将删什么、影响什么、可不可逆
    pub impact: String,
    pub reversible: bool,
    pub needs_admin: bool,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Item {
    pub id: String,
    pub name: String,
    pub risk: Risk,
    pub status: Status,
    pub detail: String,
    pub evidence: Vec<Evidence>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<Fix>,
    /// 这条检查依据的来源：注册表键、目录、命令输出
    pub source: String,
    /// 需要人看的那一句（例如「疑似废弃，不代判」）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Item {
    pub fn new(id: &str, name: &str, risk: Risk, status: Status, detail: impl Into<String>, source: impl Into<String>) -> Self {
        Item {
            id: id.to_string(),
            name: name.to_string(),
            risk,
            status,
            detail: detail.into(),
            evidence: Vec::new(),
            fix: None,
            source: source.into(),
            hint: None,
        }
    }

    pub fn ev(mut self, kind: &str, target: impl Into<String>, detail: impl Into<String>) -> Self {
        self.evidence.push(Evidence::new(kind, target, detail));
        self
    }

    pub fn evs(mut self, list: Vec<Evidence>) -> Self {
        self.evidence.extend(list);
        self
    }

    pub fn fix(mut self, fix: Fix) -> Self {
        self.fix = Some(fix);
        self
    }

    pub fn hint(mut self, text: impl Into<String>) -> Self {
        self.hint = Some(text.into());
        self
    }
}
