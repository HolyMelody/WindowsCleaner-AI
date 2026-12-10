import { useCallback, useEffect, useMemo, useState } from "react";
import {
  Dismiss16Regular,
  Settings16Regular,
  Subtract16Regular,
} from "@fluentui/react-icons";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { useTranslation } from "react-i18next";
import { loadSettings } from "../../constants/settings";
import type { CleanResult } from "../../types/clean";
import "./HomeScreen.css";

interface DriveInfo {
  mount: string;
  letter: string;
  label: string;
  total: number;
  used: number;
  free: number;
}

interface RestoreReport {
  restored: number;
  bytes: number;
  skipped: number;
  scanned: number;
  empty: boolean;
}

const GB = 1024 ** 3;

function gb(bytes: number, digits = 1): string {
  return (bytes / GB).toFixed(digits);
}

function freed(bytes: number): string {
  if (bytes >= GB) return `${(bytes / GB).toFixed(2)} GB`;
  if (bytes >= 1024 ** 2) return `${(bytes / 1024 ** 2).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${bytes} B`;
}

type Phase = "idle" | "cleaning" | "result";

export default function HomeScreen() {
  const { t } = useTranslation();
  const appWindow = getCurrentWindow();
  const [drives, setDrives] = useState<DriveInfo[]>([]);
  const [phase, setPhase] = useState<Phase>("idle");
  const [freedBytes, setFreedBytes] = useState(0);
  const [cleanError, setCleanError] = useState<string | null>(null);
  const [undoing, setUndoing] = useState(false);
  const [undoNote, setUndoNote] = useState<string | null>(null);

  const loadDrives = useCallback(async () => {
    try {
      const list = await invoke<DriveInfo[]>("get_drives");
      setDrives(list);
    } catch {
      /* 拿不到盘符时保持上一次的数字，不要跳成 0 */
    }
  }, []);

  useEffect(() => {
    void loadDrives();
  }, [loadDrives]);

  const system = drives.find((d) => d.letter.toUpperCase() === "C:") ?? drives[0];
  const others = drives.filter((d) => d !== system).slice(0, 3);

  const usedPct = system && system.total > 0
    ? Math.min(100, Math.round((system.used / system.total) * 100))
    : 0;

  const fill = useMemo(() => {
    if (usedPct >= 85) return "tight";
    if (usedPct >= 70) return "filling";
    return "";
  }, [usedPct]);

  const handleClose = async () => {
    const settings = loadSettings();
    await invoke("handle_main_close", { behavior: settings.closeBehavior });
  };

  const openCustom = async (pane: string) => {
    try {
      await invoke("open_custom_clean_window", { pane });
    } catch {
      /* 窗口建不出来时什么都不做，主界面照常可用 */
    }
  };

  const runQuickClean = async () => {
    setPhase("cleaning");
    setCleanError(null);
    setUndoNote(null);
    try {
      const result = await invoke<CleanResult>("quick_clean");
      setFreedBytes(result.bytes_freed);
      setPhase("result");
      await loadDrives();
    } catch (err) {
      setFreedBytes(0);
      setCleanError(String(err));
      setPhase("result");
    }
  };

  const undo = async () => {
    setUndoing(true);
    try {
      const report = await invoke<RestoreReport>("restore_last_clean");
      setUndoNote(
        report.empty
          ? t("home.undoEmpty", "没有可撤销的记录")
          : t("home.undoDone", "已归位 {{n}} 项，共 {{size}}", {
              n: report.restored,
              size: freed(report.bytes),
            }),
      );
      await loadDrives();
    } catch (err) {
      setUndoNote(String(err));
    } finally {
      setUndoing(false);
    }
  };

  const pillText =
    fill === "tight"
      ? t("home.pillTight", "空间紧张")
      : fill === "filling"
        ? t("home.pillFilling", "空间渐满")
        : t("home.pillRoom", "空间充裕");

  return (
    <div className="home-root">
      <div className="home-titlebar" data-tauri-drag-region>
        <div className="home-brand" data-tauri-drag-region>
          <span>OmniSweep</span>
        </div>
        <div className="home-winbtns">
          <button
            className="home-iconbtn"
            onClick={() => void invoke("open_settings_window")}
            aria-label={t("home.linkSettings", "设置")}
            title={t("home.linkSettings", "设置")}
          >
            <Settings16Regular />
          </button>
          <button
            className="home-iconbtn"
            onClick={() => void appWindow.minimize()}
            aria-label={t("titleBar.minimize", "最小化")}
            title={t("titleBar.minimize", "最小化")}
          >
            <Subtract16Regular />
          </button>
          <button
            className="home-iconbtn close"
            onClick={() => void handleClose()}
            aria-label={t("titleBar.close", "关闭")}
            title={t("titleBar.close", "关闭")}
          >
            <Dismiss16Regular />
          </button>
        </div>
      </div>

      <div className="home-body">
        <div className="home-verse">
          <h1>{t("home.verse", "时时勤拂拭，勿使惹尘埃。")}</h1>
          <p>{t("home.lineEn", "Sweep each day, lest dust gather.")}</p>
        </div>

        <div className="home-main">
          {system && (
            <button
              className="home-hero"
              onClick={() => void openCustom("disk")}
              title={t("home.cDriveClean", "C 盘专清")}
            >
              <div className="home-hero-top">
                <span className="home-hero-label">
                  {system.label} ({system.letter})
                </span>
                <span className={`home-pill ${fill}`}>{pillText}</span>
              </div>
              <div className="home-hero-num">
                <b>{gb(system.free)}</b>
                <span>GB {t("home.available", "可用")}</span>
              </div>
              <div className="home-hero-sub">
                {t("home.ofTotal", "共")} {gb(system.total, 0)} GB ·{" "}
                {t("home.used", "已用")} {usedPct}%
              </div>
              <div className="home-bar">
                <i className={fill} style={{ width: `${usedPct}%` }} />
              </div>
              <div className="home-hero-foot">
                <span>
                  {t("home.usedAmount", "已用")} {gb(system.used)} GB
                </span>
                <span className="home-hero-cta">
                  {t("home.cDriveClean", "C 盘专清")} <em>→</em>
                </span>
              </div>
            </button>
          )}

          <div className="home-cta-row">
            <button
              className="home-cta"
              onClick={() => void runQuickClean()}
              disabled={phase === "cleaning"}
            >
              {phase === "cleaning"
                ? t("home.ctaCleaning", "正在清理…")
                : t("home.ctaClean", "一键清理")}
            </button>
            <button className="home-peek" onClick={() => void openCustom("general")}>
              {t("home.ctaPeek", "先看看能清什么")}
            </button>
          </div>

          <div className="home-reassure">
            {t("home.reassure", "默认走回收站，误删可撤销。危险项一律不勾。")}
          </div>
        </div>

        <aside className="home-side">
          <div className="home-side-label">{t("home.otherDrives", "其他磁盘")}</div>

          {others.length > 0 ? (
            <div className="home-minis">
              {others.map((drive) => {
                const pct = drive.total > 0
                  ? Math.min(100, Math.round((drive.used / drive.total) * 100))
                  : 0;
                return (
                  <button
                    key={drive.letter}
                    className="home-mini"
                    onClick={() => void invoke("open_path", { path: drive.mount })}
                    title={t("home.openInExplorer", "在资源管理器中打开")}
                  >
                    <div className="home-mini-top">
                      <b>{drive.label}</b>
                      <span>
                        {t("home.used", "已用")} {pct}%
                      </span>
                    </div>
                    <div className="home-mini-num">
                      {gb(drive.free)} <span>GB {t("home.available", "可用")}</span>
                    </div>
                    <div className="home-bar">
                      <i style={{ width: `${pct}%` }} />
                    </div>
                  </button>
                );
              })}
            </div>
          ) : (
            <div className="home-side-empty">
              {t("home.noOtherDrives", "这台机器只有一块盘。")}
            </div>
          )}

          <nav className="home-links">
            <button onClick={() => void openCustom("disk")}>
              {t("home.linkDisk", "C 盘体检")}
            </button>
            <button onClick={() => void openCustom("general")}>
              {t("home.linkCustom", "自定义清理")}
            </button>
            <button onClick={() => void openCustom("softwareMove")}>
              {t("home.linkMove", "搬家迁移")}
            </button>
            <button onClick={() => void invoke("open_settings_window")}>
              {t("home.linkSettings", "设置")}
            </button>
          </nav>
        </aside>

        <div className="home-foot">
          <span>OmniSweep</span>
          <span className="home-dot">·</span>
          <span>{t("home.localOnly", "本地运行，不联网")}</span>
          <button onClick={() => void invoke("open_about_window")}>
            {t("home.linkAbout", "关于")}
          </button>
        </div>
      </div>

      {phase === "result" && (
        <div className="home-overlay" onClick={() => setPhase("idle")}>
          <div className="home-sheet" onClick={(e) => e.stopPropagation()}>
            <h2>{t("home.resultTitle", "清理完成")}</h2>
            <p className="home-sheet-num">
              {cleanError
                ? t("home.resultFailed", "没清成")
                : freedBytes > 0
                  ? `+${freed(freedBytes)}`
                  : t("home.resultNothing", "没找到可清的")}
            </p>
            <p className="home-sheet-note">
              {cleanError
                ? cleanError
                : undoNote
                  ? undoNote
                  : t("home.resultNote", "删掉的文件都进了回收站，反悔还来得及。")}
            </p>
            <div className="home-sheet-actions">
              {!cleanError && (
                <button
                  className="ghost"
                  onClick={() => void undo()}
                  disabled={undoing || undoNote !== null}
                >
                  {undoing
                    ? t("home.undoing", "正在还原…")
                    : t("home.undo", "撤销这次清理")}
                </button>
              )}
              <button className="solid" onClick={() => setPhase("idle")}>
                {t("home.done", "完成")}
              </button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}