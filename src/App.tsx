import { useEffect, useState, useCallback, Suspense, lazy } from "react";
import { makeStyles, tokens } from "@fluentui/react-components";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { useTranslation } from "react-i18next";
import TitleBar from "./components/TitleBar/TitleBar";
import DiskInfo from "./components/DiskInfo/DiskInfo";
import ActionButtons from "./components/ActionButtons/ActionButtons";
import Footer from "./components/Footer/Footer";
import { useTheme } from "./contexts/ThemeContext";
import { loadSettings, saveSettings } from "./constants/settings";
import type { AppSettings, AppTheme } from "./types/settings";
import { useAutoSizeWindow } from "./hooks/useAutoSizeWindow";

// 每个窗口都加载同一份 HTML，但只有自己的路由会被解析。
// 主窗口因此不再需要下载和解析设置、关于、捐赠、自定义清理四套代码。
const CustomCleanWindow = lazy(() => import("./components/CustomCleanWindow/CustomCleanWindow"));
const SettingsWindow = lazy(() => import("./components/SettingsWindow/SettingsWindow"));
const AboutWindow = lazy(() => import("./components/AboutWindow/AboutWindow"));
const DonateWindow = lazy(() => import("./components/DonateWindow/DonateWindow"));

const useStyles = makeStyles({
  root: {
    display: "grid",
    gridTemplateRows: "auto 1fr auto",
    height: "100vh",
    backgroundColor: tokens.colorNeutralBackground1,
    overflow: "hidden",
  },
  main: {
    display: "flex",
    flexDirection: "column",
    justifyContent: "center",
    gap: "12px",
    overflow: "hidden",
  },
});

function App() {
  const styles = useStyles();
  const { i18n } = useTranslation();
  const { setTheme } = useTheme();
  const [refreshKey, setRefreshKey] = useState(0);
  const isMainWindow = window.location.hash === "";

  useAutoSizeWindow(isMainWindow);

  const handleCleaned = useCallback(() => {
    setRefreshKey((k) => k + 1);
  }, []);

  useEffect(() => {
    const settings = loadSettings();

    // Sync to Rust on startup so taskbar-close and startup-update-check work
    invoke("set_close_behavior", { behavior: settings.closeBehavior }).catch(() => {});
    invoke("set_update_check_on_startup", { enabled: settings.updateCheckOnStartup }).catch(() => {});

    if (i18n.language !== settings.language) {
      void i18n.changeLanguage(settings.language);
    }

    const unlisten = listen("settings-changed", (event) => {
      const payload = event.payload as AppSettings;
      if (!payload) return;
      // Persist to this WebView's localStorage so
      // loadSettings() (e.g. TitleBar close) reads the latest value.
      saveSettings(payload);
      if (payload.language && i18n.language !== payload.language) {
        void i18n.changeLanguage(payload.language);
      }
      if (payload.theme) {
        const v = payload.theme as AppTheme;
        if (v === "dark" || v === "light" || v === "system") {
          setTheme(v);
        }
      }
    }).catch(() => {});

    return () => {
      unlisten.then((fn) => fn?.()).catch(() => {});
    };
  }, [i18n, setTheme]);

  const route = window.location.hash;

  if (route.startsWith("#/")) {
    const Window = route === "#/custom-clean"
      ? CustomCleanWindow
      : route === "#/settings"
        ? SettingsWindow
        : route === "#/about"
          ? AboutWindow
          : route === "#/donate"
            ? DonateWindow
            : null;
    if (Window) {
      return (
        <Suspense fallback={null}>
          <Window />
        </Suspense>
      );
    }
  }

  return (
    <div className={styles.root} data-auto-size-root>
      <TitleBar />
      <div className={styles.main} data-auto-size-main>
        <DiskInfo key={refreshKey} />
        <ActionButtons onCleaned={handleCleaned} />
      </div>
      <Footer />
    </div>
  );
}

export default App;
