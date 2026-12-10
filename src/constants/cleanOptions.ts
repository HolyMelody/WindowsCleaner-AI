import type { CleanOptionConfig } from "../types/clean";

/**
 * 推荐 = 默认勾选。
 *
 * 只有一件事能进 recommend：删掉之后你不会想要它回来。
 * 因此三类别进来：危险项（还原点、休眠文件、回收站、系统升级残留）、
 * 删了要重新下载的（本地模型、补丁安装缓存）、以及可能是你唯一副本的（WPS 自动备份）。
 * danger 项即使写了 recommend 也不会被勾上，这里在代码层再拦一次。
 */
const SEED: Array<Omit<CleanOptionConfig, "defaultChecked">> = [
  // 推荐：纯缓存，删了系统自己会重建
  { id: "prefetch", recommend: true, permanent: true },
  { id: "user_temp", recommend: true },
  { id: "windows_temp", recommend: true, permanent: true },
  { id: "system_logs", recommend: true, permanent: true },
  { id: "software_distribution", recommend: true, permanent: true },
  { id: "browser_cache", recommend: true },
  { id: "temp_files_c", recommend: true },
  { id: "log_files_c", recommend: true },
  { id: "delivery_optimization", recommend: true, permanent: true },
  { id: "thumbnails", recommend: true },
  { id: "defender", recommend: true, permanent: true },
  { id: "inet_cache", recommend: true },
  { id: "wer_reports", recommend: true, permanent: true },
  { id: "shader_cache", recommend: true },
  { id: "nvidia_debug_logs", recommend: true, permanent: true },
  { id: "ai_tools", recommend: true, featured: true },
  { id: "tencent_cache", recommend: true, featured: true },
  { id: "dev_caches", recommend: true, featured: true },
  { id: "apps_cache", recommend: true },
  { id: "winapp2", recommend: true },

  // 危险：红色标记，永不默认勾选，执行前二次确认
  { id: "restore_points", danger: true },
  { id: "hibernation", danger: true },
  { id: "recycle_bin", danger: true },
  { id: "system_leftovers", danger: true, permanent: true },

  // 不推荐：不是危险项，但删了有代价，留给你自己决定
  { id: "wps_backups", risky: true },
  { id: "msp_files", risky: true },
  { id: "ai_models", risky: true },
  { id: "store_cache", risky: true },
];

export const GENERAL_CLEAN_OPTIONS: CleanOptionConfig[] = SEED.map((option) => ({
  ...option,
  defaultChecked: Boolean(option.recommend) && !option.danger,
}));

/** 推荐项：默认勾选的那一批，界面用绿色「推荐」标签标出来。 */
export const RECOMMENDED_CLEAN_OPTION_IDS: CleanOptionConfig["id"][] = GENERAL_CLEAN_OPTIONS
  .filter((option) => option.recommend && !option.danger)
  .map((option) => option.id);

export const DEFAULT_GENERAL_CLEAN_OPTION_IDS = RECOMMENDED_CLEAN_OPTION_IDS;

/** 危险项 id，用于过滤历史选择，避免上一次的冒险被继承。 */
export const DANGER_CLEAN_OPTION_IDS: CleanOptionConfig["id"][] = GENERAL_CLEAN_OPTIONS
  .filter((option) => option.danger)
  .map((option) => option.id);