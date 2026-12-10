import { useEffect, useState } from "react";
import {
  makeStyles,
  tokens,
  Switch,
  Button,
  Text,
  Spinner,
  Dropdown,
  Option,
  Checkbox,
} from "@fluentui/react-components";
import {
  ShieldDismiss24Regular,
  ArrowSync24Regular,
  Memory16Regular,
  FolderOpen24Regular,
  ArrowSwap24Regular,
  ArrowUndo24Regular,
  DataUsage24Regular,
  Delete24Regular,
  DocumentSearch24Regular,
} from "@fluentui/react-icons";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useTranslation } from "react-i18next";

// ---------------------------------------------------------------------------
// Styles
// ---------------------------------------------------------------------------

const useStyles = makeStyles({
  root: {
    height: "100%",
    display: "grid",
    gridTemplateRows: "auto 1fr",
    minHeight: 0,
  },
  header: {
    padding: `${tokens.spacingVerticalL} ${tokens.spacingHorizontalXL}`,
    borderBottom: `1px solid ${tokens.colorNeutralStroke1}`,
  },
  title: {
    display: "block",
    fontSize: "22px",
    fontWeight: 700,
    color: tokens.colorNeutralForeground1,
  },
  body: {
    overflowY: "auto",
    padding: tokens.spacingHorizontalXL,
    display: "flex",
    flexDirection: "column",
    gap: tokens.spacingVerticalL,
  },
  section: {
    padding: tokens.spacingHorizontalL,
    borderRadius: tokens.borderRadiusLarge,
    border: `1px solid ${tokens.colorNeutralStroke1}`,
    backgroundColor: tokens.colorNeutralBackground2,
    display: "flex",
    flexDirection: "column",
    gap: tokens.spacingVerticalM,
  },
  sectionHeader: {
    display: "flex",
    alignItems: "center",
    gap: tokens.spacingHorizontalS,
  },
  sectionIcon: {
    fontSize: "20px",
    flexShrink: 0,
  },
  sectionTitle: {
    fontWeight: 700,
    fontSize: "16px",
    color: tokens.colorNeutralForeground1,
  },
  sectionDesc: {
    fontSize: "13px",
    color: tokens.colorNeutralForeground3,
    lineHeight: "20px",
  },
  riskBox: {
    padding: tokens.spacingHorizontalM,
    borderRadius: tokens.borderRadiusMedium,
    backgroundColor: "#3d1f1f",
    borderLeft: `3px solid ${tokens.colorPaletteRedBorderActive}`,
  },
  riskText: {
    fontSize: "12px",
    color: tokens.colorPaletteRedForeground1,
    lineHeight: "18px",
  },
  infoBox: {
    padding: tokens.spacingHorizontalM,
    borderRadius: tokens.borderRadiusMedium,
    backgroundColor: "#1f2e3d",
    borderLeft: `3px solid ${tokens.colorBrandForeground1}`,
  },
  infoText: {
    fontSize: "12px",
    color: tokens.colorBrandForeground1,
    lineHeight: "18px",
  },
  row: {
    display: "flex",
    alignItems: "center",
    gap: tokens.spacingHorizontalM,
  },
  numberInput: {
    width: "100px",
    padding: "4px 8px",
    fontSize: "14px",
    borderRadius: tokens.borderRadiusMedium,
    border: `1px solid ${tokens.colorNeutralStroke1}`,
    backgroundColor: tokens.colorNeutralBackground1,
    color: tokens.colorNeutralForeground1,
    outline: "none",
  },
  statusBadge: {
    display: "inline-block",
    fontSize: "12px",
    padding: "2px 10px",
    borderRadius: "12px",
    fontWeight: 600,
  },
  statusOn: {
    backgroundColor: tokens.colorPaletteGreenBackground2,
    color: tokens.colorPaletteGreenForeground1,
  },
  statusOff: {
    backgroundColor: tokens.colorPaletteRedBackground2,
    color: tokens.colorPaletteRedForeground1,
  },
  statusUnknown: {
    backgroundColor: tokens.colorNeutralBackground4,
    color: tokens.colorNeutralForeground2,
  },
  statusError: {
    display: "block",
    fontSize: "12px",
    color: tokens.colorPaletteRedForeground1,
    overflowWrap: "anywhere",
  },
  vmInputGroup: {
    display: "flex",
    flexDirection: "column",
    gap: tokens.spacingVerticalS,
  },
  vmRow: {
    display: "flex",
    alignItems: "center",
    gap: tokens.spacingHorizontalM,
  },
  // User folder migration
  folderRow: {
    display: "flex",
    alignItems: "center",
    gap: tokens.spacingHorizontalM,
    padding: `${tokens.spacingVerticalS} ${tokens.spacingHorizontalM}`,
    borderRadius: tokens.borderRadiusMedium,
    border: `1px solid ${tokens.colorNeutralStroke1}`,
    backgroundColor: tokens.colorNeutralBackground1,
  },
  folderRowMoved: {
    border: "1px solid #4caf50",
    backgroundColor: "#1b3a1b",
  },
  folderToast: {
    padding: "10px 16px",
    borderRadius: "24px",
    fontSize: "13px",
    fontWeight: 600,
    animation: "slideDown 0.3s ease",
  },
  folderToastSuccess: {
    backgroundColor: "#1b3a1b",
    color: "#6fcf6f",
    border: "1px solid #4caf50",
  },
  folderToastError: {
    backgroundColor: "#3d1414",
    color: "#f57c7c",
    border: "1px solid #d32f2f",
  },
  progressCell: {
    display: "flex",
    alignItems: "center",
    gap: "4px",
  },
  // Disk analysis
  fileRow: {
    display: "flex",
    alignItems: "center",
    gap: tokens.spacingHorizontalS,
    padding: `${tokens.spacingVerticalXS} ${tokens.spacingHorizontalS}`,
    borderRadius: tokens.borderRadiusMedium,
    backgroundColor: tokens.colorNeutralBackground1,
    fontSize: "12px",
  },
  filePath: {
    flex: 1,
    overflow: "hidden",
    textOverflow: "ellipsis",
    whiteSpace: "nowrap",
    color: tokens.colorNeutralForeground2,
  },
  fileSize: {
    fontWeight: 600,
    color: tokens.colorNeutralForeground1,
  },
  emptyHint: {
    fontSize: "13px",
    color: tokens.colorNeutralForeground3,
  },
});

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

interface AdvancedStatus {
  defenderDisabled: boolean | null;
  updateDisabled: boolean | null;
  updateServiceDisabled: boolean | null;
  pageFile: {
    initialMb: number;
    maxMb: number;
    systemManaged: boolean;
  };
}

interface UpdateStatus {
  disabled: boolean;
  serviceDisabled: boolean;
}

interface LargeFileItem {
  path: string;
  size: number;
}

interface LargeScan {
  provider: string;
  items: LargeFileItem[];
}

interface ProviderInfo {
  kind: string;
  name: string;
  version: string;
  path: string;
  homepage: string;
}

interface ResidueItem {
  path: string;
  name: string;
  size: number;
  idle_days: number;
}

function formatSize(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(0)} MB`;
  return `${(bytes / 1024).toFixed(0)} KB`;
}

// ---------------------------------------------------------------------------
// Component
// ---------------------------------------------------------------------------

export default function AdvancedPanel() {
  const styles = useStyles();
  const { t } = useTranslation();

  const [loading, setLoading] = useState(true);
  const [defenderDisabled, setDefenderDisabled] = useState<boolean | null>(null);
  const [updateDisabled, setUpdateDisabled] = useState<boolean | null>(null);
  const [updateServiceDisabled, setUpdateServiceDisabled] = useState(false);
  const [defenderBusy, setDefenderBusy] = useState(false);
  const [updateBusy, setUpdateBusy] = useState(false);
  const [defenderError, setDefenderError] = useState<string | null>(null);
  const [updateError, setUpdateError] = useState<string | null>(null);
  const [pfSystemManaged, setPfSystemManaged] = useState(true);
  const [pfInitial, setPfInitial] = useState("2048");
  const [pfMax, setPfMax] = useState("4096");
  const [pageFile, setPageFile] = useState({
    initialMb: 0,
    maxMb: 0,
    systemManaged: true,
  });

  // ---- User Folder Migration ----
  interface UserFolder {
    key: string;
    displayName: string;
    currentPath: string;
    drive: string;
    sizeBytes: number;
    onCDrive: boolean;
  }
  const [userFolders, setUserFolders] = useState<UserFolder[]>([]);
  const [folderDrives, setFolderDrives] = useState<{ letter: string; freeBytes: number }[]>([]);
  const [folderTargetDrive, setFolderTargetDrive] = useState<string>("");
  const [folderSizesLoading, setFolderSizesLoading] = useState(false);
  const [folderMoving, setFolderMoving] = useState<string | null>(null);
  const [folderProgress, setFolderProgress] = useState(0);
  const [folderOriginalPaths, setFolderOriginalPaths] = useState<Record<string, string>>({});
  const [folderNotification, setFolderNotification] = useState<{
    type: "success" | "error"; message: string;
  } | null>(null);

  // ---- Disk analysis ----
  const [largeFiles, setLargeFiles] = useState<LargeFileItem[]>([]);
  const [residue, setResidue] = useState<ResidueItem[]>([]);
  const [analysisBusy, setAnalysisBusy] = useState<"large" | "residue" | "delete" | null>(null);
  const [residuePicked, setResiduePicked] = useState<Record<string, boolean>>({});
  const [analysisMessage, setAnalysisMessage] = useState<{ type: "ok" | "err"; text: string } | null>(null);
  const [scannedLarge, setScannedLarge] = useState(false);
  const [scannedResidue, setScannedResidue] = useState(false);
  const [analysisKind, setAnalysisKind] = useState("all");
  const [largeProvider, setLargeProvider] = useState("");
  const [providers, setProviders] = useState<ProviderInfo[]>([]);

  useEffect(() => {
    invoke<ProviderInfo[]>("scan_providers")
      .then((list) => setProviders(list))
      .catch(() => {});
  }, []);

  const scanLargeFiles = async (kind: string) => {
    setAnalysisBusy("large");
    setAnalysisKind(kind);
    setAnalysisMessage(null);
    try {
      const result = await invoke<LargeScan>("scan_large_files", {
        minMb: 500,
        limit: 50,
        kind: kind === "all" ? null : kind,
      });
      setLargeFiles(result.items);
      setLargeProvider(result.provider);
      setScannedLarge(true);
    } catch (error) {
      setAnalysisMessage({ type: "err", text: t("advanced.analysis.failed", { error: String(error) }) });
    } finally {
      setAnalysisBusy(null);
    }
  };

  const scanResidue = async () => {
    setAnalysisBusy("residue");
    setAnalysisMessage(null);
    try {
      const items = await invoke<ResidueItem[]>("scan_uninstall_residue", { minMb: 100, days: 90 });
      setResidue(items);
      setResiduePicked({});
      setScannedResidue(true);
    } catch (error) {
      setAnalysisMessage({ type: "err", text: t("advanced.analysis.failed", { error: String(error) }) });
    } finally {
      setAnalysisBusy(null);
    }
  };

  const deleteResidue = async () => {
    const paths = residue.filter((item) => residuePicked[item.path]).map((item) => item.path);
    if (paths.length === 0) return;
    setAnalysisBusy("delete");
    setAnalysisMessage(null);
    try {
      const freed = await invoke<number>("delete_residue", { paths });
      setAnalysisMessage({ type: "ok", text: t("advanced.analysis.deleted", { size: formatSize(freed) }) });
      setResidue((prev) => prev.filter((item) => !residuePicked[item.path]));
      setResiduePicked({});
    } catch (error) {
      setAnalysisMessage({ type: "err", text: t("advanced.analysis.failed", { error: String(error) }) });
    } finally {
      setAnalysisBusy(null);
    }
  };

  useEffect(() => {
    // Load folder list first (fast), then scan sizes (slow)
    invoke<UserFolder[]>("get_user_folders")
      .then((f) => setUserFolders(f))
      .catch(() => {});
    setFolderSizesLoading(true);
    invoke<UserFolder[]>("scan_user_folder_sizes")
      .then((f) => { setUserFolders(f); setFolderSizesLoading(false); })
      .catch(() => setFolderSizesLoading(false));
    invoke<{ letter: string; freeBytes: number }[]>("get_available_drives")
      .then((drives) => {
        setFolderDrives(drives);
        if (drives.length > 0) {
          const best = drives.reduce((a, b) => (a.freeBytes > b.freeBytes ? a : b));
          setFolderTargetDrive(best.letter);
        }
      })
      .catch(() => {});
  }, []);

  // Listen for folder move progress
  useEffect(() => {
    const unlisten = listen<{ key: string; percent: number; status: string }>(
      "folder-move-progress",
      (event) => {
        if (event.payload.status === "done") {
          setFolderMoving(null);
          setFolderProgress(0);
          // Refresh folder info
          invoke<UserFolder[]>("scan_user_folder_sizes")
            .then((f) => setUserFolders(f))
            .catch(() => {});
        } else {
          setFolderProgress(event.payload.percent);
        }
      },
    );
    return () => { unlisten.then((fn) => fn()); };
  }, []);

  // Defer invoke so it doesn't overlap with React mount / paint cycle
  useEffect(() => {
    let mounted = true;
    const timer = setTimeout(() => {
      if (!mounted) return;
      invoke<AdvancedStatus>("get_advanced_status")
        .then((s) => {
          if (!mounted) return;
          setDefenderDisabled(s.defenderDisabled);
          setUpdateDisabled(s.updateDisabled);
          setUpdateServiceDisabled(s.updateServiceDisabled === true);
          setPageFile(s.pageFile);
          setPfSystemManaged(s.pageFile.systemManaged);
          if (!s.pageFile.systemManaged && s.pageFile.initialMb > 0) {
            setPfInitial(String(s.pageFile.initialMb));
            setPfMax(String(s.pageFile.maxMb));
          }
        })
        .catch(() => {})
        .finally(() => { if (mounted) setLoading(false); });
    }, 150);
    return () => { mounted = false; clearTimeout(timer); };
  }, []);

  // -------- Defender --------
  const toggleDefender = async (disable: boolean) => {
    setDefenderBusy(true);
    setDefenderError(null);
    try {
      const actual = await invoke<boolean>("set_defender_disabled", { disabled: disable });
      setDefenderDisabled(actual);
    } catch (error) {
      setDefenderError(t("advanced.changeFailed", { error: String(error) }));
      setDefenderDisabled(await invoke<boolean>("get_defender_status").catch(() => null));
    } finally {
      setDefenderBusy(false);
    }
  };

  // -------- Update --------
  const toggleUpdate = async (disable: boolean) => {
    setUpdateBusy(true);
    setUpdateError(null);
    try {
      const actual = await invoke<UpdateStatus>("set_update_disabled", { disabled: disable });
      setUpdateDisabled(actual.disabled);
      setUpdateServiceDisabled(actual.serviceDisabled);
    } catch (error) {
      setUpdateError(t("advanced.changeFailed", { error: String(error) }));
      const actual = await invoke<UpdateStatus>("get_update_status").catch(() => null);
      setUpdateDisabled(actual?.disabled ?? null);
      setUpdateServiceDisabled(actual?.serviceDisabled ?? false);
    } finally {
      setUpdateBusy(false);
    }
  };

  // -------- Page File --------
  const applyPageFile = async () => {
    const init = parseInt(pfInitial, 10);
    const max = parseInt(pfMax, 10);
    if (isNaN(init) || isNaN(max) || init < 0 || max < init) return;

    await invoke("set_page_file", { initialMb: init, maxMb: max }).catch(() => {});
    setPageFile({ initialMb: init, maxMb: max, systemManaged: false });
    setPfSystemManaged(false);
  };

  // ---- User Folder Move ----
  const moveFolder = async (folder: UserFolder) => {
    if (!folderTargetDrive) {
      setFolderNotification({ type: "error", message: t("advanced.folders.noTargetDrive") });
      setTimeout(() => setFolderNotification(null), 6000);
      return;
    }
    setFolderMoving(folder.key);
    setFolderProgress(0);
    setFolderNotification(null);
    // Save original path for undo
    setFolderOriginalPaths((prev) => ({ ...prev, [folder.key]: folder.currentPath }));
    try {
      await invoke("move_user_folder", {
        folderKey: folder.key,
        targetDrive: folderTargetDrive,
      });
      setFolderNotification({
        type: "success",
        message: t("advanced.folders.movedTo", {
          name: folder.displayName,
          drive: folderTargetDrive,
        }),
      });
      setTimeout(() => setFolderNotification(null), 4000);
    } catch (e) {
      setFolderNotification({ type: "error", message: String(e) });
      setTimeout(() => setFolderNotification(null), 8000);
    }
    setFolderMoving(null);
  };

  const undoFolder = async (folder: UserFolder) => {
    // 优先用本次会话记住的原路径；没有就交给后端读迁移记录，
    // 这样关掉程序再打开也还能撤回。
    const originalPath = folderOriginalPaths[folder.key] || "";
    setFolderMoving(folder.key);
    setFolderProgress(0);
    setFolderNotification(null);
    try {
      await invoke("undo_user_folder", {
        folderKey: folder.key,
        originalPath,
      });
      setFolderNotification({
        type: "success",
        message: t("advanced.folders.restoredTo", {
          name: folder.displayName,
          drive: "C",
        }),
      });
      setTimeout(() => setFolderNotification(null), 4000);
    } catch (e) {
      setFolderNotification({ type: "error", message: String(e) });
      setTimeout(() => setFolderNotification(null), 8000);
    }
    setFolderMoving(null);
  };

  const resetPageFile = async () => {
    await invoke("reset_page_file_to_system_managed").catch(() => {});
    setPageFile({ initialMb: 0, maxMb: 0, systemManaged: true });
    setPfSystemManaged(true);
    setPfInitial("2048");
    setPfMax("4096");
  };

  return (
    <section className={styles.root}>
      <header className={styles.header}>
        <Text className={styles.title}>{t("advanced.title")}</Text>
      </header>

      <div className={styles.body}>
        {/* ================================================================ */}
        {/* Windows Defender                                                 */}
        {/* ================================================================ */}
        <div className={styles.section}>
          <div className={styles.sectionHeader}>
            <ShieldDismiss24Regular className={styles.sectionIcon} />
            <Text className={styles.sectionTitle}>{t("advanced.defender.title")}</Text>
          </div>
          <Text className={styles.sectionDesc}>{t("advanced.defender.desc")}</Text>

          {loading || defenderBusy ? (
            <Spinner size="tiny" />
          ) : (
            <span
              className={`${styles.statusBadge} ${defenderDisabled === null ? styles.statusUnknown : defenderDisabled ? styles.statusOff : styles.statusOn}`}
            >
              {defenderDisabled === null
                ? t("advanced.statusUnavailable")
                : defenderDisabled
                ? t("advanced.defender.disabled")
                : t("advanced.defender.enabled")}
            </span>
          )}

          {defenderError && <Text className={styles.statusError} role="alert">{defenderError}</Text>}

          <div className={styles.riskBox}>
            <Text className={styles.riskText}>{t("advanced.defender.risk")}</Text>
          </div>

          <div className={styles.row}>
            <Switch
              checked={defenderDisabled === true}
              disabled={loading || defenderBusy || defenderDisabled === null}
              onChange={(_, data) => toggleDefender(Boolean(data.checked))}
              label={defenderDisabled === true
                ? t("advanced.defender.turnOff")
                : t("advanced.defender.turnOn")}
            />
            <Button
              appearance="outline"
              icon={<ArrowUndo24Regular />}
              disabled={loading || defenderBusy || defenderDisabled !== true}
              onClick={() => toggleDefender(false)}
            >
              {t("advanced.restoreDefault")}
            </Button>
          </div>
        </div>

        {/* ================================================================ */}
        {/* Windows Update                                                   */}
        {/* ================================================================ */}
        <div className={styles.section}>
          <div className={styles.sectionHeader}>
            <ArrowSync24Regular className={styles.sectionIcon} />
            <Text className={styles.sectionTitle}>{t("advanced.update.title")}</Text>
          </div>
          <Text className={styles.sectionDesc}>{t("advanced.update.desc")}</Text>

          {loading || updateBusy ? (
            <Spinner size="tiny" />
          ) : (
            <span
              className={`${styles.statusBadge} ${updateDisabled === null ? styles.statusUnknown : updateDisabled ? styles.statusOff : styles.statusOn}`}
            >
              {updateDisabled === null
                ? t("advanced.statusUnavailable")
                : updateServiceDisabled
                ? t("advanced.update.serviceDisabled")
                : updateDisabled
                ? t("advanced.update.disabled")
                : t("advanced.update.enabled")}
            </span>
          )}

          {updateServiceDisabled && (
            <Text className={styles.statusError}>{t("advanced.update.legacyServiceDisabled")}</Text>
          )}
          {updateError && <Text className={styles.statusError} role="alert">{updateError}</Text>}

          <div className={styles.riskBox}>
            <Text className={styles.riskText}>{t("advanced.update.risk")}</Text>
          </div>

          <div className={styles.row}>
            <Switch
              checked={updateDisabled === true}
              disabled={loading || updateBusy || updateDisabled === null}
              onChange={(_, data) => toggleUpdate(Boolean(data.checked))}
              label={updateDisabled === true
                ? t("advanced.update.turnOff")
                : t("advanced.update.turnOn")}
            />
            <Button
              appearance="outline"
              icon={<ArrowUndo24Regular />}
              disabled={loading || updateBusy || (updateDisabled !== true && !updateServiceDisabled)}
              onClick={() => toggleUpdate(false)}
            >
              {t("advanced.restoreDefault")}
            </Button>
          </div>
        </div>

        {/* ================================================================ */}
        {/* Virtual Memory (Page File)                                       */}
        {/* ================================================================ */}
        <div className={styles.section}>
          <div className={styles.sectionHeader}>
            <Memory16Regular className={styles.sectionIcon} />
            <Text className={styles.sectionTitle}>{t("advanced.virtualMemory.title")}</Text>
          </div>
          <Text className={styles.sectionDesc}>{t("advanced.virtualMemory.desc")}</Text>

          {loading ? (
            <Spinner size="tiny" />
          ) : (
            <span
              className={`${styles.statusBadge} ${pfSystemManaged ? styles.statusOn : styles.statusOff}`}
            >
              {pfSystemManaged
                ? t("advanced.virtualMemory.systemManaged")
                : `${pageFile.initialMb} MB – ${pageFile.maxMb} MB`}
            </span>
          )}

          <div className={styles.infoBox}>
            <Text className={styles.infoText}>{t("advanced.virtualMemory.restartHint")}</Text>
          </div>

          <div className={styles.vmInputGroup}>
            <Switch
              checked={pfSystemManaged}
              onChange={(_, data) => {
                const v = Boolean(data.checked);
                setPfSystemManaged(v);
                if (v) resetPageFile();
              }}
              label={t("advanced.virtualMemory.systemManagedLabel")}
            />

            {!pfSystemManaged && (
              <>
                <div className={styles.vmRow}>
                  <Text>{t("advanced.virtualMemory.initial")}</Text>
                  <input
                    className={styles.numberInput}
                    type="number"
                    min={256}
                    value={pfInitial}
                    onChange={(e) => setPfInitial(e.target.value)}
                  />
                  <Text>MB</Text>
                </div>
                <div className={styles.vmRow}>
                  <Text>{t("advanced.virtualMemory.maximum")}</Text>
                  <input
                    className={styles.numberInput}
                    type="number"
                    min={256}
                    value={pfMax}
                    onChange={(e) => setPfMax(e.target.value)}
                  />
                  <Text>MB</Text>
                </div>
                <div className={styles.row}>
                  <Button appearance="primary" onClick={applyPageFile}>
                    {t("advanced.virtualMemory.apply")}
                  </Button>
                  <Button
                    appearance="outline"
                    icon={<ArrowUndo24Regular />}
                    onClick={resetPageFile}
                  >
                    {t("advanced.restoreDefault")}
                  </Button>
                </div>
              </>
            )}
          </div>
        </div>

        {/* ================================================================ */}
        {/* User Folder Migration                                            */}
        {/* ================================================================ */}
        <div className={styles.section}>
          <div className={styles.sectionHeader}>
            <FolderOpen24Regular className={styles.sectionIcon} />
            <Text className={styles.sectionTitle}>{t("advanced.folders.title")}</Text>
          </div>
          <Text className={styles.sectionDesc}>{t("advanced.folders.desc")}</Text>

          <div className={styles.riskBox}>
            <Text className={styles.riskText}>{t("advanced.folders.risk")}</Text>
          </div>

          {/* Notification */}
          {folderNotification && (
            <div
              className={`${styles.folderToast} ${
                folderNotification.type === "success"
                  ? styles.folderToastSuccess
                  : styles.folderToastError
              }`}
            >
              <Text style={{ fontSize: "13px", fontWeight: 600 }}>
                {folderNotification.message}
              </Text>
            </div>
          )}

          {/* Movable folders (on C:) */}
          {folderDrives.length > 0 && (
            <div style={{ display: "flex", alignItems: "center", gap: "8px", marginBottom: "4px" }}>
              <Text style={{ fontSize: "13px" }}>{t("advanced.folders.targetDrive")}</Text>
              <Dropdown
                value={folderTargetDrive ? `${folderTargetDrive}:` : ""}
                selectedOptions={folderTargetDrive ? [folderTargetDrive] : []}
                onOptionSelect={(_, data) => setFolderTargetDrive(data.optionValue ?? "")}
                style={{ minWidth: "200px" }}
              >
                {folderDrives.map((drive) => (
                  <Option key={drive.letter} value={drive.letter}>
                    {`${drive.letter}: (${(drive.freeBytes / (1024 * 1024 * 1024)).toFixed(0)} GB ${t("advanced.folders.free")})`}
                  </Option>
                ))}
              </Dropdown>
            </div>
          )}

          {userFolders.filter((f) => f.onCDrive).map((f) => {
            const isMoving = folderMoving === f.key;
            const sizeStr = f.sizeBytes >= 1024 * 1024 * 1024
              ? `${(f.sizeBytes / (1024 * 1024 * 1024)).toFixed(1)} GB`
              : f.sizeBytes >= 1024 * 1024
                ? `${(f.sizeBytes / (1024 * 1024)).toFixed(0)} MB`
                : `${(f.sizeBytes / 1024).toFixed(0)} KB`;
            return (
              <div key={f.key} className={styles.folderRow}>
                <div style={{ display: "flex", flexDirection: "column", gap: "2px", flex: 1 }}>
                  <Text style={{ fontWeight: 600, fontSize: "14px" }}>{f.displayName}</Text>
                  <Text style={{ fontSize: "11px", color: "var(--colorNeutralForeground3)" }}>
                    {f.currentPath}
                  </Text>
                  <Text style={{ fontSize: "12px", color: "var(--colorNeutralForeground2)" }}>
                    {folderSizesLoading ? t("advanced.folders.calculating") : sizeStr}
                  </Text>
                </div>
                {isMoving ? (
                  <div className={styles.progressCell}>
                    <Text style={{ fontSize: "11px" }}>{folderProgress}%</Text>
                  </div>
                ) : (
                  <Button
                    size="small"
                    appearance="primary"
                    icon={<ArrowSwap24Regular />}
                    disabled={folderMoving !== null}
                    onClick={() => moveFolder(f)}
                  >
                    {t("advanced.folders.move")}
                  </Button>
                )}
              </div>
            );
          })}

          {/* Moved folders (not on C:) */}
          {userFolders.filter((f) => !f.onCDrive).map((f) => {
            const isMoving = folderMoving === f.key;
            return (
              <div key={f.key} className={`${styles.folderRow} ${styles.folderRowMoved}`}>
                <div style={{ display: "flex", flexDirection: "column", gap: "2px", flex: 1 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: "6px" }}>
                    <Text style={{ fontWeight: 600, fontSize: "14px" }}>{f.displayName}</Text>
                    <span style={{
                      display: "inline-block",
                      fontSize: "11px",
                      padding: "0 6px",
                      borderRadius: "8px",
                      fontWeight: 600,
                      backgroundColor: "var(--colorPaletteGreenBackground2)",
                      color: "var(--colorPaletteGreenForeground1)",
                    }}>
                      {f.drive}:
                    </span>
                  </div>
                  <Text style={{ fontSize: "11px", color: "var(--colorNeutralForeground3)" }}>
                    {f.currentPath}
                  </Text>
                </div>
                {isMoving ? (
                  <div className={styles.progressCell}>
                    <Text style={{ fontSize: "11px" }}>{folderProgress}%</Text>
                  </div>
                ) : (
                  <Button
                    size="small"
                    appearance="outline"
                    icon={<ArrowUndo24Regular />}
                    disabled={folderMoving !== null}
                    onClick={() => undoFolder(f)}
                  >
                    {t("advanced.folders.undo")}
                  </Button>
                )}
              </div>
            );
          })}

          {userFolders.length === 0 && !folderSizesLoading && (
            <Text style={{ fontSize: "13px", color: "var(--colorNeutralForeground3)" }}>
              {t("advanced.folders.noneOnC")}
            </Text>
          )}

          {folderSizesLoading && (
            <Spinner size="tiny" label={t("advanced.folders.scanning")} />
          )}
        </div>

        {/* ================================================================ */}
        {/* Disk usage analysis                                              */}
        {/* ================================================================ */}
        <div className={styles.section}>
          <div className={styles.sectionHeader}>
            <DataUsage24Regular className={styles.sectionIcon} />
            <Text className={styles.sectionTitle}>{t("advanced.analysis.title")}</Text>
          </div>
          <Text className={styles.sectionDesc}>{t("advanced.analysis.desc")}</Text>

          {analysisMessage && (
            <div className={`${styles.folderToast} ${
              analysisMessage.type === "ok" ? styles.folderToastSuccess : styles.folderToastError
            }`}>
              <Text style={{ fontSize: "13px", fontWeight: 600 }}>{analysisMessage.text}</Text>
            </div>
          )}

          <div className={styles.row}>
            {[
              { kind: "all", label: t("advanced.analysis.kindAll") },
              { kind: "video", label: t("advanced.analysis.kindVideo") },
              { kind: "installer", label: t("advanced.analysis.kindInstaller") },
              { kind: "archive", label: t("advanced.analysis.kindArchive") },
            ].map((item) => (
              <Button
                key={item.kind}
                appearance={analysisKind === item.kind && scannedLarge ? "primary" : "secondary"}
                size="small"
                disabled={analysisBusy !== null}
                onClick={() => scanLargeFiles(item.kind)}
              >
                {item.label}
              </Button>
            ))}
            <Button
              appearance="secondary"
              size="small"
              icon={<DocumentSearch24Regular />}
              disabled={analysisBusy !== null}
              onClick={scanResidue}
            >
              {t("advanced.analysis.scanResidue")}
            </Button>
            {analysisBusy && <Spinner size="tiny" label={t("advanced.analysis.scanning")} />}
          </div>

          {providers.length > 0 && (
            <Text className={styles.emptyHint}>
              {t("advanced.analysis.providers", {
                list: providers.map((p) => `${p.name} ${p.version}`).join("、"),
              })}
            </Text>
          )}
          {largeProvider && (
            <Text className={styles.emptyHint}>
              {t("advanced.analysis.byProvider", { provider: largeProvider })}
            </Text>
          )}

          {largeFiles.length > 0 && (
            <div style={{ display: "flex", flexDirection: "column", gap: "3px" }}>
              {largeFiles.map((file) => (
                <div key={file.path} className={styles.fileRow} title={file.path}>
                  <Text className={styles.filePath}>{file.path}</Text>
                  <Text className={styles.fileSize}>{formatSize(file.size)}</Text>
                </div>
              ))}
            </div>
          )}
          {scannedLarge && largeFiles.length === 0 && (
            <Text className={styles.emptyHint}>{t("advanced.analysis.largeEmpty")}</Text>
          )}

          {residue.length > 0 && (
            <>
              <div style={{ display: "flex", flexDirection: "column", gap: "3px" }}>
                {residue.map((item) => (
                  <div key={item.path} className={styles.fileRow} title={item.path}>
                    <Checkbox
                      checked={Boolean(residuePicked[item.path])}
                      onChange={(_, data) =>
                        setResiduePicked((prev) => ({ ...prev, [item.path]: Boolean(data.checked) }))
                      }
                    />
                    <Text className={styles.filePath}>{item.name}</Text>
                    <Text style={{ fontSize: "11px", color: "var(--colorNeutralForeground3)" }}>
                      {t("advanced.analysis.residueMeta", {
                        size: formatSize(item.size),
                        days: item.idle_days,
                      })}
                    </Text>
                  </div>
                ))}
              </div>
              <div className={styles.row}>
                <Button
                  appearance="primary"
                  icon={<Delete24Regular />}
                  disabled={analysisBusy !== null || !Object.values(residuePicked).some(Boolean)}
                  onClick={deleteResidue}
                >
                  {t("advanced.analysis.deleteSelected")}
                </Button>
              </div>
            </>
          )}
          {scannedResidue && residue.length === 0 && (
            <Text className={styles.emptyHint}>{t("advanced.analysis.residueEmpty")}</Text>
          )}
        </div>
      </div>
    </section>
  );
}
