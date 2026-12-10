import { Component, Suspense, lazy, useCallback, useEffect, useState } from "react";
import { makeStyles, tokens, Text, Spinner } from "@fluentui/react-components";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useTranslation } from "react-i18next";
import TitleBar from "../TitleBar/TitleBar";
import GeneralCleanPanel from "./GeneralCleanPanel";
import CustomCleanNav, { type CustomCleanSection } from "./CustomCleanNav";
import type { CleanOptionId } from "../../types/clean";
import { DEFAULT_GENERAL_CLEAN_OPTION_IDS, DANGER_CLEAN_OPTION_IDS } from "../../constants/cleanOptions";

// 非首屏面板按需加载：AdvancedPanel 与 SoftwareMovePanel 加起来占了前端体积的一大半，
// 打开窗口时没必要先下载再解析它们。
const DiskPanel = lazy(() => import("./DiskPanel"));
const ScheduledCleanPanel = lazy(() => import("./ScheduledCleanPanel"));
const AdvancedPanel = lazy(() => import("./AdvancedPanel"));
const SoftwareMovePanel = lazy(() => import("./SoftwareMovePanel"));

const useStyles = makeStyles({
  root: {
    display: "grid",
    gridTemplateRows: "auto 1fr",
    height: "100vh",
    backgroundColor: tokens.colorNeutralBackground1,
    overflow: "hidden",
  },
  body: {
    display: "grid",
    gridTemplateColumns: "168px 1fr",
    minHeight: 0,
  },
  content: {
    minWidth: 0,
    minHeight: 0,
    overflow: "hidden",
  },
});

// Prevent a single panel crash from blanking the entire window
class PanelErrorBoundary extends Component<
  { children: React.ReactNode; errorTitle: string },
  { hasError: boolean; errorMsg: string }
> {
  constructor(props: { children: React.ReactNode; errorTitle: string }) {
    super(props);
    this.state = { hasError: false, errorMsg: "" };
  }
  static getDerivedStateFromError(error: Error) {
    return { hasError: true, errorMsg: error?.message || String(error) };
  }
  componentDidCatch(error: Error) {
    this.setState({ errorMsg: error?.message || String(error) });
  }
  render() {
    if (this.state.hasError) {
      return (
        <div style={{ padding: 24 }}>
          <Text style={{ color: "var(--colorNeutralForeground3)", display: "block", marginBottom: 8 }}>
            {this.props.errorTitle}
          </Text>
          <Text style={{ fontSize: 12, color: "var(--colorPaletteRedForeground1)", whiteSpace: "pre-wrap" }}>
            {this.state.errorMsg}
          </Text>
        </div>
      );
    }
    return this.props.children;
  }
}

const CC_OPTIONS_KEY = "wc-custom-clean-options";

function loadSavedOptions(): CleanOptionId[] {
  try {
    const raw = localStorage.getItem(CC_OPTIONS_KEY);
    if (!raw) return DEFAULT_GENERAL_CLEAN_OPTION_IDS;
    const parsed = JSON.parse(raw);
    if (Array.isArray(parsed)) {
      // 危险项不继承：上次手滑勾了还原点，不该变成这一次的默认。
      const safe = (parsed as CleanOptionId[]).filter((id) => !DANGER_CLEAN_OPTION_IDS.includes(id));
      if (safe.length > 0) return safe;
    }
  } catch { /* ignore */ }
  return DEFAULT_GENERAL_CLEAN_OPTION_IDS;
}

function saveOptions(options: CleanOptionId[]) {
  localStorage.setItem(CC_OPTIONS_KEY, JSON.stringify(options));
}

const SECTIONS: CustomCleanSection[] = [
  "general",
  "scheduled",
  "disk",
  "advanced",
  "softwareMove",
];

function asSection(value: unknown): CustomCleanSection | null {
  return typeof value === "string" && SECTIONS.includes(value as CustomCleanSection)
    ? (value as CustomCleanSection)
    : null;
}

export default function CustomCleanWindow() {
  const styles = useStyles();
  const { t } = useTranslation();
  const [section, setSection] = useState<CustomCleanSection>("general");
  const [cleaning, setCleaning] = useState(false);

  // Lifted state so ScheduledCleanPanel can read the user's selected options
  const [selectedOptions, setSelectedOptions] = useState<CleanOptionId[]>(
    loadSavedOptions,
  );

  const handleSelectedOptionsChange = useCallback((options: CleanOptionId[]) => {
    setSelectedOptions(options);
    saveOptions(options);
  }, []);

  // 从主界面的 C 盘卡点进来时，直接停在「C 盘专清」。
  // 挂载前就存进后端的用 take_pending_pane 取，窗口已开着的用事件当场切。
  useEffect(() => {
    let alive = true;
    invoke<string | null>("take_pending_pane")
      .then((pane) => {
        const target = asSection(pane);
        if (alive && target) setSection(target);
      })
      .catch(() => {});

    const unlisten = listen<string>("custom-clean-pane", (event) => {
      const target = asSection(event.payload);
      if (alive && target) setSection(target);
    }).catch(() => {});

    return () => {
      alive = false;
      unlisten.then((fn) => fn?.()).catch(() => {});
    };
  }, []);

  const renderContent = () => {
    switch (section) {
      case "general":
        return (
          <GeneralCleanPanel
            selectedOptions={selectedOptions}
            onSelectedOptionsChange={handleSelectedOptionsChange}
            cleaning={cleaning}
            onCleaningChange={setCleaning}
          />
        );
      case "scheduled":
        return <ScheduledCleanPanel selectedOptions={selectedOptions} />;
      case "disk":
        return <DiskPanel onGoToAdvanced={() => setSection("advanced")} />;
      case "advanced":
        return <AdvancedPanel />;
      case "softwareMove":
        return <SoftwareMovePanel />;
      default:
        return (
          <GeneralCleanPanel
            selectedOptions={selectedOptions}
            onSelectedOptionsChange={handleSelectedOptionsChange}
            cleaning={cleaning}
            onCleaningChange={setCleaning}
          />
        );
    }
  };

  return (
    <div className={styles.root}>
      <TitleBar showIcon={false} title={t("customClean.windowTitle")} />
      <div className={styles.body}>
        <CustomCleanNav selected={section} onSelect={setSection} disabled={cleaning} />
        <main className={styles.content}>
          <PanelErrorBoundary key={section} errorTitle={t("customClean.panelError")}>
            <Suspense
              fallback={
                <div style={{ display: "flex", justifyContent: "center", padding: 32 }}>
                  <Spinner />
                </div>
              }
            >
              {renderContent()}
            </Suspense>
          </PanelErrorBoundary>
        </main>
      </div>
    </div>
  );
}
