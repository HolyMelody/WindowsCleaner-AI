import { useEffect, useState } from "react";
import { Dismiss16Regular } from "@fluentui/react-icons";
import { invoke } from "@tauri-apps/api/core";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { openUrl } from "@tauri-apps/plugin-opener";
import { useTranslation } from "react-i18next";
import "./AboutWindow.css";

const UPSTREAM = "https://github.com/darkmatter2048/WindowsCleaner";
const FORK = "https://github.com/HolyMelody/WindowsCleaner-AI";

export default function AboutWindow() {
  const { t } = useTranslation();
  const appWindow = getCurrentWindow();
  const [version, setVersion] = useState("");

  useEffect(() => {
    invoke<string>("fetch_app_version").then(setVersion).catch(() => setVersion("?"));
  }, []);

  return (
    <div className="about-root">
      <div className="about-titlebar" data-tauri-drag-region>
        <span data-tauri-drag-region>{t("about.windowTitle", "关于")}</span>
        <button
          className="about-close"
          onClick={() => void appWindow.close()}
          aria-label={t("titleBar.close", "关闭")}
        >
          <Dismiss16Regular />
        </button>
      </div>

      <div className="about-body">
        <div className="about-name">OmniSweep</div>
        <div className="about-version">v{version || "..."}</div>

        <div className="about-rule" />

        <p className="about-line">
          <span>{t("about.forkedFrom", "改编自")}</span>
          <button onClick={() => void openUrl(UPSTREAM)}>
            darkmatter2048/WindowsCleaner
          </button>
        </p>
        <p className="about-line">
          <span>{t("about.thisRepo", "本仓库")}</span>
          <button onClick={() => void openUrl(FORK)}>
            HolyMelody/WindowsCleaner-AI
          </button>
        </p>

        <p className="about-note">
          {t("about.licenseLine", "遵循 CC BY-NC-SA 4.0，改动见 ROADMAP。")}
        </p>
      </div>

      <div className="about-foot">{t("home.localOnly", "本地运行，不联网")}</div>
    </div>
  );
}