import { useCallback, useEffect, useMemo, useState } from "react";
import {
  makeStyles,
  tokens,
  Button,
  Spinner,
  Text,
} from "@fluentui/react-components";
import {
  ArrowSync24Regular,
  Copy24Regular,
  FolderOpen24Regular,
} from "@fluentui/react-icons";
import { invoke } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";

interface DirNode {
  name: string;
  path: string;
  bytes: number;
  kind: string;
  note: string;
  partial: boolean;
}

interface Item {
  name: string;
  path: string;
  bytes: number;
  note: string;
  action: string;
  partial: boolean;
}

interface CReport {
  total: number;
  used: number;
  free: number;
  top: DirNode[];
  relocatable: Item[];
  defaults: Item[];
  report_only: Item[];
  install_dirs: Item[];
  elapsed_ms: number;
  cached_age_secs: number;
  deep: boolean;
}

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
  titleRow: {
    display: "flex",
    alignItems: "center",
    justifyContent: "space-between",
    gap: tokens.spacingHorizontalM,
  },
  title: {
    display: "block",
    fontSize: "22px",
    fontWeight: 700,
    color: tokens.colorNeutralForeground1,
  },
  subtitle: {
    color: tokens.colorNeutralForeground3,
    marginTop: tokens.spacingVerticalXS,
    display: "block",
  },
  meter: {
    marginTop: tokens.spacingVerticalM,
    height: "14px",
    borderRadius: tokens.borderRadiusCircular,
    backgroundColor: tokens.colorNeutralBackground3,
    overflow: "hidden",
    display: "flex",
  },
  meterUsed: {
    backgroundColor: tokens.colorBrandBackground,
  },
  meterWarn: {
    backgroundColor: tokens.colorPaletteRedBackground3,
  },
  meterLegend: {
    display: "flex",
    justifyContent: "space-between",
    marginTop: tokens.spacingVerticalXS,
    fontSize: "12px",
    color: tokens.colorNeutralForeground3,
  },
  body: {
    minHeight: 0,
    overflowY: "auto",
    padding: tokens.spacingHorizontalXL,
    display: "flex",
    flexDirection: "column",
    gap: tokens.spacingVerticalL,
  },
  group: {
    display: "flex",
    flexDirection: "column",
    gap: tokens.spacingVerticalXS,
  },
  groupTitle: {
    display: "block",
    fontSize: "15px",
    fontWeight: 700,
    color: tokens.colorNeutralForeground1,
  },
  groupNote: {
    display: "block",
    fontSize: "12px",
    color: tokens.colorNeutralForeground3,
    marginBottom: tokens.spacingVerticalXS,
    lineHeight: "18px",
  },
  row: {
    display: "grid",
    gridTemplateColumns: "1fr auto auto",
    alignItems: "center",
    gap: tokens.spacingHorizontalS,
    padding: `${tokens.spacingVerticalS} ${tokens.spacingHorizontalM}`,
    borderRadius: tokens.borderRadiusMedium,
    border: `1px solid ${tokens.colorNeutralStroke1}`,
    backgroundColor: tokens.colorNeutralBackground2,
  },
  rowWarn: {
    border: `1px solid ${tokens.colorPaletteRedBorder2}`,
    backgroundColor: tokens.colorPaletteRedBackground1,
  },
  rowMain: {
    minWidth: 0,
    display: "flex",
    flexDirection: "column",
    gap: "2px",
  },
  rowTitle: {
    display: "flex",
    alignItems: "center",
    gap: tokens.spacingHorizontalXS,
    flexWrap: "wrap",
  },
  name: {
    fontWeight: 600,
    color: tokens.colorNeutralForeground1,
  },
  size: {
    fontWeight: 600,
    fontVariantNumeric: "tabular-nums",
    color: tokens.colorNeutralForeground1,
  },
  note: {
    fontSize: "12px",
    color: tokens.colorNeutralForeground3,
    lineHeight: "18px",
    overflowWrap: "anywhere",
  },
  path: {
    fontSize: "11px",
    color: tokens.colorNeutralForeground4,
    overflowWrap: "anywhere",
  },
  bar: {
    height: "6px",
    borderRadius: tokens.borderRadiusCircular,
    backgroundColor: tokens.colorNeutralBackground4,
    overflow: "hidden",
    marginTop: "2px",
  },
  barFill: {
    height: "100%",
    backgroundColor: tokens.colorBrandBackground2,
  },
  tag: {
    fontSize: "11px",
    lineHeight: "16px",
    padding: "0 6px",
    borderRadius: tokens.borderRadiusSmall,
    border: `1px solid ${tokens.colorNeutralStroke2}`,
    color: tokens.colorNeutralForeground3,
    backgroundColor: tokens.colorNeutralBackground3,
  },
  dangerTag: {
    fontSize: "11px",
    lineHeight: "16px",
    padding: "0 6px",
    borderRadius: tokens.borderRadiusSmall,
    color: tokens.colorNeutralForegroundOnBrand,
    backgroundColor: tokens.colorPaletteRedBackground3,
  },
  empty: {
    color: tokens.colorNeutralForeground3,
    fontSize: "12px",
  },
  actions: {
    display: "flex",
    gap: tokens.spacingHorizontalXS,
  },
});

function formatBytes(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  if (bytes >= 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  if (bytes >= 1024) return `${(bytes / 1024).toFixed(0)} KB`;
  return `${bytes} B`;
}

interface Props {
  onGoToAdvanced: () => void;
}

export default function DiskPanel({ onGoToAdvanced }: Props) {
  const styles = useStyles();
  const { t } = useTranslation();
  const [report, setReport] = useState<CReport | null>(null);
  const [loading, setLoading] = useState(true);
  const [deepRunning, setDeepRunning] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);

  const load = useCallback(async (force = false) => {
    setLoading(true);
    setError(null);
    try {
      // 先要一份"能秒回"的：有 24 小时内的缓存就直接用，没有才现算一份快速估算
      const quick = await invoke<CReport>("disk_report", { deep: false, force });
      setReport(quick);
      setLoading(false);
      // 已经是精算结果（缓存命中）就不必再跑一遍
      if (quick.deep && !force) return;
      setDeepRunning(true);
      const precise = await invoke<CReport>("disk_report", { deep: true, force });
      setReport(precise);
    } catch (err) {
      setError(String(err));
    } finally {
      setLoading(false);
      setDeepRunning(false);
    }
  }, []);

  useEffect(() => {
    void load();
  }, [load]);

  const usedPercent = useMemo(() => {
    if (!report || report.total === 0) return 0;
    return Math.min(100, Math.round((report.used / report.total) * 100));
  }, [report]);

  const maxTop = useMemo(() => {
    if (!report || report.top.length === 0) return 1;
    return Math.max(...report.top.map((node) => node.bytes), 1);
  }, [report]);

  const copy = async (text: string) => {
    try {
      await navigator.clipboard.writeText(text);
      setCopied(text);
      window.setTimeout(() => setCopied(null), 1500);
    } catch {
      /* 剪贴板不可用时静默失败，命令本身仍可见可选 */
    }
  };

  const openPath = async (path: string) => {
    try {
      await invoke("open_path", { path });
    } catch {
      /* 打开失败不阻断浏览 */
    }
  };

  return (
    <section className={styles.root}>
      <header className={styles.header}>
        <div className={styles.titleRow}>
          <div>
            <Text className={styles.title}>{t("customClean.disk.title")}</Text>
            <Text className={styles.subtitle}>{t("customClean.disk.subtitle")}</Text>
          </div>
          <Button
            appearance="subtle"
            icon={loading ? <Spinner size="tiny" /> : <ArrowSync24Regular />}
            onClick={() => void load(true)}
            disabled={loading}
          >
            {t("customClean.disk.refresh")}
          </Button>
        </div>

        {report && report.total > 0 && (
          <>
            <div className={styles.meter}>
              <div
                className={`${styles.meterUsed} ${usedPercent >= 90 ? styles.meterWarn : ""}`}
                style={{ width: `${usedPercent}%` }}
              />
            </div>
            <div className={styles.meterLegend}>
              <Text>
                {t("customClean.disk.usedOf", {
                  used: formatBytes(report.used),
                  total: formatBytes(report.total),
                  percent: usedPercent,
                })}
              </Text>
              <Text>{t("customClean.disk.free", { free: formatBytes(report.free) })}</Text>
            </div>
          </>
        )}
      </header>

      <div className={styles.body}>
        {error && <Text style={{ color: tokens.colorPaletteRedForeground1 }}>{error}</Text>}

        {report && (
          <>
            <div className={styles.group}>
              <Text className={styles.groupTitle}>{t("customClean.disk.topTitle")}</Text>
              <Text className={styles.groupNote}>{t("customClean.disk.topNote")}</Text>
              {report.top.map((node) => (
                <div className={styles.row} key={node.path}>
                  <div className={styles.rowMain}>
                    <span className={styles.rowTitle}>
                      <Text className={styles.name}>{node.name}</Text>
                      {node.partial && <Text className={styles.tag}>{t("customClean.disk.partial")}</Text>}
                      <Text className={styles.path}>{node.path}</Text>
                    </span>
                    <div className={styles.bar}>
                      <div
                        className={styles.barFill}
                        style={{ width: `${Math.round((node.bytes / maxTop) * 100)}%` }}
                      />
                    </div>
                    <Text className={styles.note}>{node.note}</Text>
                  </div>
                  <Text className={styles.size}>{node.partial ? "≥" : ""}{formatBytes(node.bytes)}</Text>
                  <div className={styles.actions}>
                    <Button
                      size="small"
                      appearance="subtle"
                      icon={<FolderOpen24Regular />}
                      onClick={() => void openPath(node.path)}
                      title={t("customClean.disk.open")}
                    />
                  </div>
                </div>
              ))}
            </div>

            <div className={styles.group}>
              <Text className={styles.groupTitle}>{t("customClean.disk.relocateTitle")}</Text>
              <Text className={styles.groupNote}>{t("customClean.disk.relocateNote")}</Text>
              {report.relocatable.length === 0 && (
                <Text className={styles.empty}>{t("customClean.disk.none")}</Text>
              )}
              {report.relocatable.map((row) => (
                <div className={styles.row} key={`${row.name}-${row.path}`}>
                  <div className={styles.rowMain}>
                    <span className={styles.rowTitle}>
                      <Text className={styles.name}>{row.name}</Text>
                      <Text className={styles.path}>{row.path}</Text>
                    </span>
                    <Text className={styles.note}>{row.note}</Text>
                  </div>
                  <Text className={styles.size}>{row.partial ? "≥" : ""}{formatBytes(row.bytes)}</Text>
                  <div className={styles.actions}>
                    <Button size="small" appearance="subtle" onClick={onGoToAdvanced}>
                      {t("customClean.disk.goMigrate")}
                    </Button>
                  </div>
                </div>
              ))}
            </div>

            <div className={styles.group}>
              <Text className={styles.groupTitle}>{t("customClean.disk.defaultsTitle")}</Text>
              <Text className={styles.groupNote}>{t("customClean.disk.defaultsNote")}</Text>
              {report.defaults.length === 0 && (
                <Text className={styles.empty}>{t("customClean.disk.none")}</Text>
              )}
              {report.defaults.map((row) => (
                <div className={styles.row} key={`${row.name}-${row.path}`}>
                  <div className={styles.rowMain}>
                    <span className={styles.rowTitle}>
                      <Text className={styles.name}>{row.name}</Text>
                      <Text className={styles.path}>{row.path}</Text>
                    </span>
                    <Text className={styles.note}>{row.note}</Text>
                    {row.action && row.action !== "只报告" && (
                      <Text className={styles.path}>{row.action}</Text>
                    )}
                  </div>
                  <Text className={styles.size}>{row.partial ? "≥" : ""}{formatBytes(row.bytes)}</Text>
                  <div className={styles.actions}>
                    {row.action && row.action !== "只报告" && (
                      <Button
                        size="small"
                        appearance="subtle"
                        icon={<Copy24Regular />}
                        onClick={() => void copy(row.action)}
                        title={t("customClean.disk.copyCommand")}
                      >
                        {copied === row.action ? t("customClean.disk.copied") : t("customClean.disk.copy")}
                      </Button>
                    )}
                  </div>
                </div>
              ))}
            </div>

            <div className={styles.group}>
              <Text className={styles.groupTitle}>{t("customClean.disk.installTitle")}</Text>
              <Text className={styles.groupNote}>{t("customClean.disk.installNote")}</Text>
              {report.install_dirs.map((row) => (
                <div className={styles.row} key={`install-${row.name}`}>
                  <div className={styles.rowMain}>
                    <span className={styles.rowTitle}>
                      <Text className={styles.name}>{row.name}</Text>
                      <Text className={styles.path}>{row.path}</Text>
                    </span>
                    <Text className={styles.note}>{row.note}</Text>
                    {row.action && <Text className={styles.path}>{row.action}</Text>}
                  </div>
                  <Text className={styles.size}>{row.partial ? "≥" : ""}{formatBytes(row.bytes)}</Text>
                  <div className={styles.actions}>
                    {row.action && (
                      <Button
                        size="small"
                        appearance="subtle"
                        icon={<Copy24Regular />}
                        onClick={() => void copy(row.action)}
                      >
                        {copied === row.action ? t("customClean.disk.copied") : t("customClean.disk.copy")}
                      </Button>
                    )}
                  </div>
                </div>
              ))}
            </div>

            <div className={styles.group}>
              <Text className={styles.groupTitle}>{t("customClean.disk.reportOnlyTitle")}</Text>
              <Text className={styles.groupNote}>{t("customClean.disk.reportOnlyNote")}</Text>
              {report.report_only.length === 0 && (
                <Text className={styles.empty}>{t("customClean.disk.none")}</Text>
              )}
              {report.report_only.map((row) => (
                <div className={`${styles.row} ${styles.rowWarn}`} key={`${row.name}-${row.path}`}>
                  <div className={styles.rowMain}>
                    <span className={styles.rowTitle}>
                      <Text className={styles.name}>{row.name}</Text>
                      <Text className={styles.dangerTag}>{t("customClean.disk.reportOnlyTag")}</Text>
                      <Text className={styles.path}>{row.path}</Text>
                    </span>
                    <Text className={styles.note}>{row.note}</Text>
                  </div>
                  <Text className={styles.size}>{row.partial ? "≥" : ""}{formatBytes(row.bytes)}</Text>
                  <div className={styles.actions} />
                </div>
              ))}
            </div>

            <Text className={styles.groupNote}>
              {deepRunning
                ? t("customClean.disk.deepRunning")
                : report.cached_age_secs > 0
                  ? t("customClean.disk.cached", {
                      minutes: Math.max(1, Math.round(report.cached_age_secs / 60)),
                    })
                  : report.deep
                    ? t("customClean.disk.elapsed", { ms: report.elapsed_ms })
                    : t("customClean.disk.quick")}
            </Text>
          </>
        )}

        {loading && !report && (
          <div style={{ display: "flex", justifyContent: "center", padding: 24 }}>
            <Spinner />
          </div>
        )}
      </div>
    </section>
  );
}