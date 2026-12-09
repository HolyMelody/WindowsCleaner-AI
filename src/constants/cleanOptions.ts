import type { CleanOptionConfig } from "../types/clean";

export const GENERAL_CLEAN_OPTIONS: CleanOptionConfig[] = [
  { id: "prefetch", defaultChecked: true, permanent: true },
  { id: "user_temp", defaultChecked: true },
  { id: "windows_temp", defaultChecked: true, permanent: true },
  { id: "system_logs", defaultChecked: true, permanent: true },
  { id: "software_distribution", defaultChecked: true, permanent: true },
  { id: "browser_cache", defaultChecked: true },
  { id: "temp_files_c", defaultChecked: true },
  { id: "log_files_c", defaultChecked: false },
  { id: "restore_points", defaultChecked: false, danger: true },
  { id: "hibernation", defaultChecked: false, danger: true },
  { id: "delivery_optimization", defaultChecked: true, permanent: true },
  { id: "thumbnails", defaultChecked: true },
  { id: "defender", defaultChecked: true, permanent: true },
  { id: "inet_cache", defaultChecked: true },
  { id: "wer_reports", defaultChecked: true, permanent: true },
  { id: "shader_cache", defaultChecked: true },
  { id: "nvidia_debug_logs", defaultChecked: true, permanent: true },
  { id: "wps_backups", defaultChecked: true },
  { id: "ai_tools", defaultChecked: true, featured: true },
  { id: "tencent_cache", defaultChecked: true, featured: true },
  { id: "dev_caches", defaultChecked: true, featured: true },
  { id: "winapp2", defaultChecked: true },
  { id: "recycle_bin", defaultChecked: false, danger: true },
  { id: "system_leftovers", defaultChecked: false, danger: true, permanent: true },
  { id: "ai_models", defaultChecked: false, risky: true },
  { id: "msp_files", defaultChecked: false, risky: true },
];

export const DEFAULT_GENERAL_CLEAN_OPTION_IDS = GENERAL_CLEAN_OPTIONS
  .filter((option) => option.defaultChecked)
  .map((option) => option.id);


