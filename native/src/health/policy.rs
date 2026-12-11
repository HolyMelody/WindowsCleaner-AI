// 风险三级 + 用户可调策略。这一条是红线：
//   Safe    上限 Auto
//   Confirm 上限 Ask
//   Never   上限 Ask —— 永远到不了 Auto
// 用户只能把策略调得更严（Auto→Ask→Off），不能越过上限。
// 任何「让用户把 Never 项改成自动」的改动都是把不可逆损失交给一键按钮。

use crate::health::model::{Policy, Risk};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct PolicyFile {
    #[serde(default)]
    pub items: BTreeMap<String, String>,
}

pub fn ceiling(risk: Risk) -> Policy {
    match risk {
        Risk::Safe => Policy::Auto,
        Risk::Confirm => Policy::Ask,
        Risk::Never => Policy::Ask,
    }
}

fn rank(p: Policy) -> u8 {
    match p {
        Policy::Auto => 0,
        Policy::Ask => 1,
        Policy::Off => 2,
    }
}

/// 把用户想要的值夹到上限以内。只会更严，不会更松。
pub fn clamp(risk: Risk, wanted: Policy) -> Policy {
    if rank(wanted) < rank(ceiling(risk)) {
        ceiling(risk)
    } else {
        wanted
    }
}

pub fn default_policy(risk: Risk) -> Policy {
    match risk {
        Risk::Safe => Policy::Auto,
        Risk::Confirm => Policy::Ask,
        Risk::Never => Policy::Ask,
    }
}

pub fn dir() -> PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(base).join("Dustless").join("health")
}

pub fn file() -> PathBuf {
    dir().join("policy.json")
}

#[derive(Clone, Default)]
pub struct Store {
    raw: BTreeMap<String, Policy>,
}

impl Store {
    pub fn load() -> Store {
        let mut raw = BTreeMap::new();
        if let Ok(bytes) = std::fs::read(file()) {
            if let Ok(file) = serde_json::from_slice::<PolicyFile>(&bytes) {
                for (id, value) in file.items {
                    if let Some(p) = Policy::parse(&value) {
                        raw.insert(id, p);
                    }
                }
            }
        }
        Store { raw }
    }

    /// 读某条策略并按风险夹紧。夹紧动作在读取处做，不在写入处做，
    /// 这样即使有人直接手改 policy.json 也越不过上限。
    pub fn get(&self, id: &str, risk: Risk) -> Policy {
        let wanted = self.raw.get(id).copied().unwrap_or_else(|| default_policy(risk));
        clamp(risk, wanted)
    }

    pub fn requested(&self, id: &str, risk: Risk) -> Policy {
        self.raw.get(id).copied().unwrap_or_else(|| default_policy(risk))
    }

    pub fn set(&mut self, id: &str, risk: Risk, wanted: Policy) -> Policy {
        let effective = clamp(risk, wanted);
        self.raw.insert(id.to_string(), effective);
        effective
    }

    pub fn save(&self) -> Result<(), String> {
        std::fs::create_dir_all(dir()).map_err(|e| e.to_string())?;
        let payload = PolicyFile {
            items: self
                .raw
                .iter()
                .map(|(k, v)| (k.clone(), v.as_str().to_string()))
                .collect(),
        };
        let bytes = serde_json::to_vec_pretty(&payload).map_err(|e| e.to_string())?;
        std::fs::write(file(), bytes).map_err(|e| e.to_string())
    }

    pub fn entries(&self) -> &BTreeMap<String, Policy> {
        &self.raw
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_can_never_be_auto() {
        assert_eq!(clamp(Risk::Never, Policy::Auto), Policy::Ask);
        assert_eq!(clamp(Risk::Never, Policy::Ask), Policy::Ask);
        assert_eq!(clamp(Risk::Never, Policy::Off), Policy::Off);
        let mut store = Store::default();
        assert_eq!(store.set("browser.cookies", Risk::Never, Policy::Auto), Policy::Ask);
        assert_eq!(store.get("browser.cookies", Risk::Never), Policy::Ask);
    }

    #[test]
    fn confirm_ceiling_is_ask() {
        assert_eq!(clamp(Risk::Confirm, Policy::Auto), Policy::Ask);
        assert_eq!(clamp(Risk::Confirm, Policy::Off), Policy::Off);
    }

    #[test]
    fn safe_allows_all_three() {
        assert_eq!(clamp(Risk::Safe, Policy::Auto), Policy::Auto);
        assert_eq!(clamp(Risk::Safe, Policy::Ask), Policy::Ask);
        assert_eq!(clamp(Risk::Safe, Policy::Off), Policy::Off);
    }

    #[test]
    fn hand_edited_file_is_still_clamped() {
        let mut raw = BTreeMap::new();
        raw.insert("x".to_string(), Policy::Auto);
        let store = Store { raw };
        assert_eq!(store.get("x", Risk::Never), Policy::Ask);
        assert_eq!(store.get("x", Risk::Confirm), Policy::Ask);
        assert_eq!(store.get("x", Risk::Safe), Policy::Auto);
    }
}
