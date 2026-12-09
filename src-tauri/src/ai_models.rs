use std::path::PathBuf;

use crate::file_cleanup::CleanupPlan;

/// 本地大模型权重。删掉不会丢对话，但下次用要重新下载（几 GB 起），
/// 因此这一项在界面上默认不勾，只在明确要腾空间时才清。
const RULES: &[(&str, &str)] = &[
    // Ollama
    ("USERPROFILE", ".ollama\\models\\blobs"),
    // Hugging Face Hub
    ("USERPROFILE", ".cache\\huggingface\\hub"),
    ("USERPROFILE", ".cache\\huggingface\\xet"),
    // LM Studio
    ("USERPROFILE", ".cache\\lm-studio\\models"),
    ("USERPROFILE", ".lmstudio\\models"),
    // Jan / GPT4All / Msty
    ("USERPROFILE", "jan\\models"),
    ("LOCALAPPDATA", "nomic.ai\\GPT4All"),
    ("APPDATA", "Msty\\models"),
    // 显存/推理缓存
    ("LOCALAPPDATA", "NVIDIA\\DXCache"),
    ("LOCALAPPDATA", "NVIDIA\\GLCache"),
];

pub(crate) fn append_rules(plan: &mut CleanupPlan) {
    for (variable, relative) in RULES {
        if let Some(base) = std::env::var_os(variable).filter(|value| !value.is_empty()) {
            plan.add_folder(&PathBuf::from(base).join(relative));
        }
    }
}