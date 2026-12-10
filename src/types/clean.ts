export interface CleanResult {
  bytes_freed: number;
  errors: string[];
}

export type CleanOptionId =
  | "prefetch"
  | "user_temp"
  | "windows_temp"
  | "system_logs"
  | "software_distribution"
  | "browser_cache"
  | "temp_files_c"
  | "restore_points"
  | "hibernation"
  | "delivery_optimization"
  | "thumbnails"
  | "defender"
  | "inet_cache"
  | "wer_reports"
  | "shader_cache"
  | "nvidia_debug_logs"
  | "wps_backups"
  | "ai_tools"
  | "tencent_cache"
  | "winapp2"
  | "msp_files"
  | "recycle_bin"
  | "log_files_c"
  | "dev_caches"
  | "system_leftovers"
  | "ai_models"
  | "apps_cache"
  | "store_cache";

export interface CleanOptionConfig {
  id: CleanOptionId;
  defaultChecked: boolean;
  /** 推荐项：安全、删了会自己重建，默认勾选并在界面上标绿 */
  recommend?: boolean;
  risky?: boolean;
  /** 重点项：整行宽卡片，标题更大 */
  featured?: boolean;
  /** 系统目录，直接删除，不进回收站、不可撤销 */
  permanent?: boolean;
  /** 危险项：红色标记，默认不勾，执行前需二次确认 */
  danger?: boolean;
}

export interface RestoreReport {
  restored: number;
  bytes: number;
  skipped: number;
  scanned: number;
  items: string[];
  empty: boolean;
}

export interface CleanRequest {
  options: CleanOptionId[];
}
