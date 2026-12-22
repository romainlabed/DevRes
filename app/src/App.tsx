import { createContext, ReactNode, useContext, useEffect, useState } from "react";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { AppWindow, Boxes, Cog, Cpu, Gamepad2, Gauge, Gpu, HardDrive, MemoryStick, Minus, Moon, BrushCleaning, Sliders, Square, Sun, X } from "lucide-react";
import { call, Profile, ProfilesState, Settings, setFormatLang, Snapshot, useEvent, useSnapshot } from "./api";
import { applyStyle } from "./accent";
import { LangContext, translate } from "./i18n";
import { BellButton, BgTasks, ScanWork, UiProvider, WorkBar } from "./ui";
import Overview from "./pages/Overview";
import Memory from "./pages/Memory";
import CpuPage from "./pages/Cpu";
import GpuPage from "./pages/Gpu";
import Docker from "./pages/Docker";
import Storage from "./pages/Storage";
import Programs from "./pages/Programs";
import Candidates from "./pages/Candidates";
import WslSettings from "./pages/WslSettings";
import Profiles from "./pages/Profiles";
import { ProfileMenu, ProfileSwitch } from "./ProfileSwitch";
import AiPanel from "./AiPanel";
import SettingsPage from "./pages/Settings";

type SettingsCtx = { settings: Settings; /** the active one */ profile?: Profile; update: (patch: Partial<Settings>) => Promise<void> };
const SCtx = createContext<SettingsCtx>(null!);
export const useSettings = () => useContext(SCtx);

const SnapCtx = createContext<Snapshot | null>(null);
export const useSnap = () => useContext(SnapCtx);

export type Page = "overview" | "memory" | "cpu" | "gpu" | "docker" | "storage" | "programs" | "candidates" | "profiles" | "wsl" | "settings";
const NavCtx = createContext<(p: Page) => void>(() => {});
export const useNav = () => useContext(NavCtx);

function useSystemDark() {
  const q = window.matchMedia("(prefers-color-scheme: dark)");
  const [dark, setDark] = useState(q.matches);
  useEffect(() => {
    const f = (e: MediaQueryListEvent) => setDark(e.matches);
    q.addEventListener("change", f);
    return () => q.removeEventListener("change", f);
  }, []);
  return dark;
}

export default function App() {
  const [settings, setSettings] = useState<Settings | null>(null);
  const [active, setActive] = useState("");
  const [page, setPage] = useState<Page>("overview");
  const [version, setVersion] = useState("");
  const snap = useSnapshot();
  const sysDark = useSystemDark();
  const openPending = () => { call<Page | null>("page_pending").then((p) => p && setPage(p)); };
  const loadActive = () => call<ProfilesState>("profiles_state").then((s) => setActive(s.saved.active));
  useEvent("profile-changed", loadActive);
  useEvent("settings-changed", () => { call<Settings>("get_settings").then(setSettings); }); // by the assistant or MCP
  useEvent("open-page", openPending); // a notification was clicked

  useEffect(() => {
    loadActive().finally(() => call<Settings>("get_settings").then(setSettings)); // the profile first: its style is there from the first frame
    call<string>("app_version").then(setVersion);
    openPending(); // the window may have been opened by that click
    const vis = () => call("set_visible", { visible: document.visibilityState === "visible" });
    vis(); // a reload leaves it hidden
    document.addEventListener("visibilitychange", vis);
    return () => document.removeEventListener("visibilitychange", vis);
  }, []);

  const profile = settings?.profiles.find((p) => p.id === active);
  const look = profile?.style ?? settings;
  const dark = settings?.theme === "dark" || (settings?.theme !== "light" && sysDark);
  useEffect(() => { document.documentElement.dataset.theme = dark ? "dark" : "light"; }, [dark]);
  useEffect(() => { if (settings) applyStyle(look!); }, [look?.accent.join(), look?.backdrop]);
  useEffect(() => {
    if (settings) { setFormatLang(settings.language); document.documentElement.lang = settings.language; }
  }, [settings?.language]);

  if (!settings) return null;
  const lang = settings.language;
  const t = (k: string) => translate(lang, k);
  const update = async (patch: Partial<Settings>) => {
    const next = { ...settings, ...patch };
    setSettings(next);
    await call("save_settings", { new: next });
  };
  const win = getCurrentWindow();
  const live = !!snap && Date.now() / 1000 - snap.ts < 10;

  const nav: [Page, string, ReactNode][] = [
    ["overview", "Vue d'ensemble", <Gauge size={18} />],
    ["memory", "Mémoire", <MemoryStick size={18} />],
    ["cpu", "Processeur", <Cpu size={18} />],
    ["gpu", "Carte graphique", <Gpu size={18} />],
    ["docker", "Docker", <Boxes size={18} />],
    ["storage", "Stockage", <HardDrive size={18} />],
    ["programs", "Programmes", <AppWindow size={18} />],
  ];
  const nav2: [Page, string, ReactNode][] = [
    ["candidates", "Nettoyage", <BrushCleaning size={18} />],
    ["profiles", "Profils", <Gamepad2 size={18} />],
    ["wsl", "Réglages WSL", <Sliders size={18} />],
  ];
  const Pages: Record<Page, () => ReactNode> = {
    overview: Overview, memory: Memory, cpu: CpuPage, gpu: GpuPage, docker: Docker, storage: Storage, programs: Programs,
    candidates: Candidates, profiles: Profiles, wsl: WslSettings, settings: SettingsPage,
  };
  const Current = Pages[page];
  const item = ([p, label, icon]: [Page, string, ReactNode]) => (
    <button key={p} className={`nav ${page === p ? "active" : ""}`} onClick={() => setPage(p)} aria-current={page === p ? "page" : undefined}>
      {icon}{t(label)}{p === "cpu" && !!snap?.windows?.hogs.length && <span className="count">{snap.windows.hogs.length}</span>}
    </button>
  );

  return (
    <LangContext.Provider value={lang}>
      <SCtx.Provider value={{ settings, profile, update }}>
        <SnapCtx.Provider value={snap}>
          <NavCtx.Provider value={setPage}>
            <UiProvider>
              <div className="shell">
                <header className="titlebar" data-tauri-drag-region>
                  <div className="brand" data-tauri-drag-region>
                    <div className="logo"><span><i style={{ height: 5 }} /><i style={{ height: 8 }} /><i style={{ height: 11 }} /></span></div>
                    Atlas
                  </div>
                  <div className="spacer" data-tauri-drag-region />
                  <div className="live" data-tauri-drag-region>
                    <span className={`dot ${live ? "" : "off"}`} />{live ? t("En direct") : t("En pause")}
                  </div>
                  <ProfileMenu />
                  <BellButton />
                  <button className="btn ghost icon sm" style={{ WebkitAppRegion: "no-drag" } as any} title={t("Thème")}
                    onClick={() => update({ theme: dark ? "light" : "dark" })}>
                    {dark ? <Sun size={16} /> : <Moon size={16} />}
                  </button>
                  <div className="winbtns" style={{ WebkitAppRegion: "no-drag" } as any}>
                    <button aria-label="minimize" onClick={() => win.minimize()}><Minus size={16} /></button>
                    <button aria-label="maximize" onClick={() => win.toggleMaximize()}><Square size={13} /></button>
                    <button aria-label="close" className="close" onClick={() => win.close()}><X size={16} /></button>
                  </div>
                </header>
                <nav className="sidebar">
                  <div className="nav-section">{t("Surveiller")}</div>
                  {nav.map(item)}
                  <div className="nav-section">{t("Agir")}</div>
                  {nav2.map(item)}
                  <div style={{ marginTop: "auto" }} />
                  <BgTasks />
                  {item(["settings", "Paramètres", <Cog size={18} />])}
                  <div className="foot"><span>Atlas {version}</span></div>
                </nav>
                <WorkBar />
                <ScanWork />
                <main className="main">
                  <Current key={page} />
                </main>
                <AiPanel />
                <ProfileSwitch />
              </div>
            </UiProvider>
          </NavCtx.Provider>
        </SnapCtx.Provider>
      </SCtx.Provider>
    </LangContext.Provider>
  );
}
