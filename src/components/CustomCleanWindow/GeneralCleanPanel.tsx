import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  makeStyles,
  tokens,
  Button,
  Checkbox,
  Dialog,
  DialogActions,
  DialogBody,
  DialogContent,
  DialogSurface,
  DialogTitle,
  DialogTrigger,
  Spinner,
  Text,
} from "@fluentui/react-components";
import {
  CheckmarkCircle24Regular,
  ErrorCircle24Regular,
} from "@fluentui/react-icons";
import { invoke } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";
import FreeSupportButton from "../Support/FreeSupportButton";
import { openFreeSupport } from "../../constants/support";
import { GENERAL_CLEAN_OPTIONS, DEFAULT_GENERAL_CLEAN_OPTION_IDS, RECOMMENDED_CLEAN_OPTION_IDS } from "../../constants/cleanOptions";
import type { CleanOptionId, CleanResult, RestoreReport } from "../../types/clean";

const useStyles = makeStyles({
  root: {
    height: "100%",
    display: "grid",
    gridTemplateRows: "auto 1fr auto",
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
    marginBottom: tokens.spacingVerticalXS,
  },
  subtitle: {
    color: tokens.colorNeutralForeground3,
  },
  list: {
    minHeight: 0,
    overflowY: "auto",
    display: "grid",
    gridTemplateColumns: "repeat(auto-fit, minmax(360px, 1fr))",
    alignContent: "start",
    gap: tokens.spacingVerticalS,
    padding: tokens.spacingHorizontalXL,
  },
  option: {
    display: "flex",
    alignItems: "flex-start",
    gap: tokens.spacingHorizontalS,
    minHeight: "76px",
    minWidth: 0,
    padding: tokens.spacingHorizontalM,
    borderRadius: tokens.borderRadiusMedium,
    border: `1px solid ${tokens.colorNeutralStroke1}`,
    backgroundColor: tokens.colorNeutralBackground2,
  },
  optionText: {
    display: "flex",
    flexDirection: "column",
    gap: "2px",
    minWidth: 0,
    flex: 1,
  },
  optionTitle: {
    fontWeight: 600,
    color: tokens.colorNeutralForeground1,
  },
  optionDesc: {
    fontSize: "12px",
    color: tokens.colorNeutralForeground3,
    lineHeight: "18px",
    whiteSpace: "normal",
    overflowWrap: "anywhere",
  },
  featuredOption: {
    gridColumn: "1 / -1",
    minHeight: "auto",
    padding: `${tokens.spacingVerticalM} ${tokens.spacingHorizontalL}`,
    gap: tokens.spacingHorizontalM,
    border: `1px solid ${tokens.colorBrandStroke1}`,
    backgroundColor: tokens.colorBrandBackground2,
  },
  featuredTitle: {
    fontSize: "16px",
    fontWeight: 700,
  },
  featuredDesc: {
    fontSize: "13px",
    lineHeight: "20px",
    color: tokens.colorNeutralForeground2,
  },
  titleRow: {
    display: "flex",
    alignItems: "center",
    gap: tokens.spacingHorizontalS,
    flexWrap: "wrap",
    rowGap: "4px",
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
  risky: {
    color: tokens.colorPaletteYellowForeground2,
  },
  dangerOption: {
    border: `1px solid ${tokens.colorPaletteRedBorder2}`,
    backgroundColor: tokens.colorPaletteRedBackground1,
  },
  dangerTitle: {
    color: tokens.colorPaletteRedForeground1,
  },
  dangerTag: {
    fontSize: "11px",
    lineHeight: "16px",
    padding: "0 6px",
    borderRadius: tokens.borderRadiusSmall,
    color: tokens.colorNeutralForegroundOnBrand,
    backgroundColor: tokens.colorPaletteRedBackground3,
  },
  recommendTag: {
    fontSize: "11px",
    lineHeight: "16px",
    padding: "0 6px",
    borderRadius: tokens.borderRadiusSmall,
    color: tokens.colorNeutralForegroundOnBrand,
    backgroundColor: tokens.colorPaletteGreenBackground3,
  },
  hint: {
    display: "block",
    marginTop: tokens.spacingVerticalXS,
    fontSize: "12px",
    color: tokens.colorNeutralForeground3,
  },
  aiRow: {
    display: "flex",
    alignItems: "center",
    gap: tokens.spacingHorizontalS,
    flexWrap: "wrap",
    marginTop: tokens.spacingVerticalS,
  },
  aiStatus: {
    fontSize: "12px",
    color: tokens.colorNeutralForeground3,
    whiteSpace: "normal",
    overflowWrap: "anywhere",
    minWidth: 0,
  },
  permanentTag: {
    fontSize: "11px",
    lineHeight: "16px",
    padding: "0 6px",
    borderRadius: tokens.borderRadiusSmall,
    color: tokens.colorNeutralForegroundOnBrand,
    backgroundColor: tokens.colorPaletteMarigoldBackground3,
  },
  footer: {
    display: "flex",
    alignItems: "center",
    justifyContent: "space-between",
    padding: `${tokens.spacingVerticalM} ${tokens.spacingHorizontalXL}`,
    borderTop: `1px solid ${tokens.colorNeutralStroke1}`,
    backgroundColor: tokens.colorNeutralBackground2,
  },
  footerActions: {
    display: "flex",
    gap: tokens.spacingHorizontalS,
  },
  count: {
    color: tokens.colorNeutralForeground3,
  },
  dialogIcon: {
    fontSize: "40px",
  },
  dialogOk: {
    color: tokens.colorPaletteGreenForeground1,
  },
  dialogErr: {
    color: tokens.colorPaletteRedForeground1,
  },
  dialogActions: {
    flexWrap: "wrap",
    justifyContent: "center",
  },
  supportError: {
    display: "block",
    marginTop: tokens.spacingVerticalS,
    color: tokens.colorPaletteRedForeground1,
    fontSize: "12px",
  },
});

function formatFreed(bytes: number): string {
  if (bytes >= 1024 * 1024 * 1024) {
    return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
  }
  if (bytes >= 1024 * 1024) {
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }
  if (bytes >= 1024) {
    return `${(bytes / 1024).toFixed(1)} KB`;
  }
  return `${bytes} B`;
}

interface Props {
  selectedOptions: CleanOptionId[];
  onSelectedOptionsChange: (options: CleanOptionId[]) => void;
  cleaning: boolean;
  onCleaningChange: (cleaning: boolean) => void;
}

export default function GeneralCleanPanel({ selectedOptions, onSelectedOptionsChange, cleaning, onCleaningChange }: Props) {
  const styles = useStyles();
  const { t } = useTranslation();
  const [dialogOpen, setDialogOpen] = useState(false);
  const [dangerPending, setDangerPending] = useState<CleanOptionId[] | null>(null);
  const [supportError, setSupportError] = useState<string | null>(null);
  const [dialogResult, setDialogResult] = useState<{ ok: boolean; message: string }>({
    ok: true,
    message: "",
  });

  const selectedSet = useMemo(() => new Set(selectedOptions), [selectedOptions]);

  const [aiStatus, setAiStatus] = useState<string | null>(null);
  const [aiBusy, setAiBusy] = useState(false);
  const lastProposal = useRef(0);

  // MCP 或外部 AI 提交建议后，界面自动同步勾选；仍然由用户按"开始清理"才真删。
  useEffect(() => {
    const timer = window.setInterval(async () => {
      try {
        const proposal = await invoke<{ selected: string[]; reason: string; updated_at: number } | null>(
          "ai_pending_proposal",
        );
        if (proposal && proposal.updated_at > lastProposal.current) {
          lastProposal.current = proposal.updated_at;
          onSelectedOptionsChange(proposal.selected as CleanOptionId[]);
          setAiStatus(t("customClean.general.aiProposalApplied", { count: proposal.selected.length }));
        }
      } catch {
        /* 没有建议文件时什么都不做 */
      }
    }, 3000);
    return () => window.clearInterval(timer);
  }, [onSelectedOptionsChange, t]);

  const exportSnapshot = useCallback(async () => {
    setAiBusy(true);
    setAiStatus(t("customClean.general.aiExporting"));
    try {
      const path = await invoke<string>("export_ai_snapshot");
      setAiStatus(t("customClean.general.aiExportDone", { path }));
    } catch (error) {
      setAiStatus(`${t("clean.failed")}: ${String(error)}`);
    } finally {
      setAiBusy(false);
    }
  }, [t]);

  const importSuggestion = useCallback(async () => {
    setAiBusy(true);
    try {
      const outcome = await invoke<{ selected: string[]; rejected: string[]; reason: string }>(
        "import_ai_suggestion",
        { path: null },
      );
      if (outcome.selected.length > 0) {
        onSelectedOptionsChange(outcome.selected as CleanOptionId[]);
      }
      setAiStatus(
        outcome.selected.length === 0
          ? t("customClean.general.aiImportEmpty")
          : t("customClean.general.aiImportDone", {
              count: outcome.selected.length,
              rejected: outcome.rejected.length,
            }),
      );
    } catch (error) {
      setAiStatus(`${t("clean.failed")}: ${String(error)}`);
    } finally {
      setAiBusy(false);
    }
  }, [onSelectedOptionsChange, t]);

  const toggleOption = (id: CleanOptionId, checked: boolean) => {
    if (cleaning) return;
    if (checked) {
      if (!selectedOptions.includes(id)) onSelectedOptionsChange([...selectedOptions, id]);
    } else {
      onSelectedOptionsChange(selectedOptions.filter((item) => item !== id));
    }
  };

  const permanentSelected = useMemo(
    () => GENERAL_CLEAN_OPTIONS.filter((option) => option.permanent && selectedOptions.includes(option.id)),
    [selectedOptions],
  );

  const runClean = async () => {
    if (cleaning || selectedOptions.length === 0) return;
    const dangers = GENERAL_CLEAN_OPTIONS.filter(
      (option) => option.danger && selectedOptions.includes(option.id),
    );
    if (dangers.length > 0) {
      setDangerPending(dangers.map((option) => option.id));
      return;
    }
    await doClean(false);
  };

  const doClean = async (confirmed: boolean) => {
    if (cleaning || selectedOptions.length === 0) return;

    onCleaningChange(true);
    setSupportError(null);
    try {
      const result = await invoke<CleanResult>("clean_selected", {
        request: { options: selectedOptions, confirmed },
      });
      const freed = formatFreed(result.bytes_freed);
      const errorNote = result.errors.length > 0
        ? ` ${t("customClean.general.errors", { count: result.errors.length })}`
        : "";
      // 系统目录里的项不进回收站，必须如实说清楚，不能让人以为都能撤回。
      const permanentNotice = permanentSelected.length > 0
        ? ` ${t("customClean.general.permanentNotice", { count: permanentSelected.length })}`
        : "";
      setDialogResult({
        ok: true,
        message: `${result.bytes_freed > 0 ? `${t("clean.freed")}: ${freed}` : t("clean.nothing")}${errorNote}${permanentNotice}`,
      });
    } catch (err) {
      setDialogResult({
        ok: false,
        message: `${t("clean.failed")}: ${String(err)}`,
      });
    } finally {
      onCleaningChange(false);
      setDialogOpen(true);
    }
  };

  const runUndo = async () => {
    if (cleaning) return;
    onCleaningChange(true);
    setSupportError(null);
    try {
      const report = await invoke<RestoreReport>("restore_last_clean");
      if (report.empty) {
        setDialogResult({ ok: false, message: t("customClean.general.undoEmpty") });
      } else if (report.restored === 0) {
        setDialogResult({ ok: false, message: t("customClean.general.undoNothing", { count: report.scanned }) });
      } else {
        setDialogResult({
          ok: true,
          message: t("customClean.general.undoDone", {
            count: report.restored,
            size: formatFreed(report.bytes),
          }),
        });
      }
    } catch (err) {
      setDialogResult({ ok: false, message: `${t("clean.failed")}: ${String(err)}` });
    } finally {
      onCleaningChange(false);
      setDialogOpen(true);
    }
  };

  const handleFreeSupport = () => {
    setDialogOpen(false);
    window.requestAnimationFrame(() => {
      openFreeSupport().catch((error) => {
        console.error("Failed to open support page", error);
        setSupportError(t("support.openFailed"));
        setDialogOpen(true);
      });
    });
  };

  return (
    <section className={styles.root}>
      <header className={styles.header}>
        <Text className={styles.title}>{t("customClean.general.title")}</Text>
        <Text className={styles.subtitle}>{t("customClean.general.subtitle")}</Text>
        <Text className={styles.hint}>
          {t("customClean.general.recommendHint", { count: RECOMMENDED_CLEAN_OPTION_IDS.length })}
        </Text>
        <div className={styles.aiRow}>
          <Button appearance="subtle" size="small" onClick={exportSnapshot} disabled={cleaning || aiBusy}>
            {t("customClean.general.aiExport")}
          </Button>
          <Button appearance="subtle" size="small" onClick={importSuggestion} disabled={cleaning || aiBusy}>
            {t("customClean.general.aiImport")}
          </Button>
          {aiBusy && <Spinner size="tiny" />}
          {aiStatus && <Text className={styles.aiStatus}>{aiStatus}</Text>}
        </div>
      </header>

      <div className={styles.list}>
        {[...GENERAL_CLEAN_OPTIONS].sort((a, b) => Number(Boolean(b.featured)) - Number(Boolean(a.featured))).map((option) => (
          <label
            className={`${styles.option} ${option.featured ? styles.featuredOption : ""} ${option.danger ? styles.dangerOption : ""}`}
            key={option.id}
          >
            <Checkbox
              checked={selectedSet.has(option.id)}
              disabled={cleaning}
              onChange={(_, data) => toggleOption(option.id, Boolean(data.checked))}
            />
            <span className={styles.optionText}>
              <span className={styles.titleRow}>
                <Text className={`${option.featured ? styles.featuredTitle : styles.optionTitle} ${option.danger ? styles.dangerTitle : option.risky ? styles.risky : ""}`}>
                  {t(`customClean.options.${option.id}.title`)}
                </Text>
                {option.danger && (
                  <Text className={styles.dangerTag}>{t("customClean.general.danger")}</Text>
                )}
                {option.recommend && !option.danger && (
                  <Text className={styles.recommendTag}>{t("customClean.general.recommend")}</Text>
                )}
                {option.risky && (
                  <Text className={styles.tag}>{t("customClean.general.notRecommended")}</Text>
                )}
                {option.permanent && (
                  <Text className={styles.permanentTag}>{t("customClean.general.permanent")}</Text>
                )}
              </span>
              <Text className={option.featured ? styles.featuredDesc : styles.optionDesc}>
                {t(`customClean.options.${option.id}.description`)}
              </Text>
            </span>
          </label>
        ))}
      </div>

      <footer className={styles.footer}>
        <Text className={styles.count}>{t("customClean.general.selected", { count: selectedOptions.length })}</Text>
        <div className={styles.footerActions}>
          <Button appearance="subtle" onClick={runUndo} disabled={cleaning}>
            {t("customClean.general.undo")}
          </Button>
          <Button appearance="subtle" onClick={() => onSelectedOptionsChange(RECOMMENDED_CLEAN_OPTION_IDS)} disabled={cleaning}>
            {t("customClean.general.pickRecommended")}
          </Button>
          <Button appearance="subtle" onClick={() => onSelectedOptionsChange(DEFAULT_GENERAL_CLEAN_OPTION_IDS)} disabled={cleaning}>
            {t("customClean.general.reset")}
          </Button>
          <Button appearance="secondary" onClick={() => onSelectedOptionsChange(GENERAL_CLEAN_OPTIONS.map((option) => option.id))} disabled={cleaning}>
            {t("customClean.general.selectAll")}
          </Button>
          <Button appearance="primary" onClick={runClean} disabled={cleaning || selectedOptions.length === 0}>
            {cleaning ? <Spinner size="tiny" /> : t("customClean.general.run")}
          </Button>
        </div>
      </footer>

      <Dialog open={dangerPending !== null} onOpenChange={(_, data) => { if (!data.open) setDangerPending(null); }}>
        <DialogSurface>
          <DialogBody>
            <DialogTitle>{t("customClean.general.dangerTitle")}</DialogTitle>
            <DialogContent>
              <Text block>{t("customClean.general.dangerBody")}</Text>
              <ul style={{ margin: "8px 0 0", paddingLeft: "20px" }}>
                {(dangerPending ?? []).map((id) => (
                  <li key={id}>
                    <Text weight="semibold">{t(`customClean.options.${id}.title`)}</Text>
                    <Text> — {t(`customClean.options.${id}.description`)}</Text>
                  </li>
                ))}
              </ul>
            </DialogContent>
            <DialogActions>
              <Button appearance="secondary" onClick={() => setDangerPending(null)}>
                {t("customClean.general.dangerCancel")}
              </Button>
              <Button
                appearance="primary"
                onClick={() => {
                  setDangerPending(null);
                  void doClean(true);
                }}
              >
                {t("customClean.general.dangerConfirm")}
              </Button>
            </DialogActions>
          </DialogBody>
        </DialogSurface>
      </Dialog>

      <Dialog open={dialogOpen} onOpenChange={(_, data) => setDialogOpen(data.open)}>
        <DialogSurface>
          <DialogBody>
            <DialogTitle>
              {dialogResult.ok ? (
                <CheckmarkCircle24Regular className={`${styles.dialogIcon} ${styles.dialogOk}`} />
              ) : (
                <ErrorCircle24Regular className={`${styles.dialogIcon} ${styles.dialogErr}`} />
              )}
            </DialogTitle>
            <DialogContent>
              {dialogResult.message}
              {supportError && <Text className={styles.supportError} role="alert">{supportError}</Text>}
            </DialogContent>
            <DialogActions className={styles.dialogActions}>
              {dialogResult.ok && <FreeSupportButton onClick={handleFreeSupport} />}
              <DialogTrigger disableButtonEnhancement>
                <Button appearance="primary">{t("clean.ok")}</Button>
              </DialogTrigger>
            </DialogActions>
          </DialogBody>
        </DialogSurface>
      </Dialog>
    </section>
  );
}
