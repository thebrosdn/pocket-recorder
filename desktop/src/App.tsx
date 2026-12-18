import { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { MantineProvider } from "@mantine/core";
import { api, AppInfo, CardInfo, Category, UpdateInfo, DownloadEvent, errorText, ImportOutcome, JobEvent, ModelStatus, PageSummary, Recording, Settings } from "./api";
import Sidebar from "./components/Sidebar";
import Toasts, { Toast } from "./components/Toasts";
import { applyTheme, isDarkTheme, onSystemThemeChange } from "./theme";
import Inbox from "./views/Inbox";
import PageView from "./views/PageView";
import TasksView from "./views/TasksView";
import SettingsView from "./views/SettingsView";

export type Route = { view: "inbox" } | { view: "tasks" } | { view: "settings" } | { view: "page"; pageId: string };

interface AppCtx {
  route: Route;
  go: (r: Route) => void;
  recordings: Recording[];
  pages: PageSummary[];
  categories: Category[];
  settings: Settings;
  info: AppInfo | null;
  models: ModelStatus[];
  cards: CardInfo[];
  refresh: () => Promise<void>;
  refreshSettings: () => Promise<void>;
  refreshModels: () => Promise<void>;
  setSetting: (key: string, value: string) => Promise<void>;
  toast: (text: string, kind?: Toast["kind"]) => void;
  importFiles: (paths: string[]) => Promise<void>;
  reportImport: (out: ImportOutcome[]) => void;
  /** Model downloads in progress or failed, by model id. */
  downloads: Record<string, ModelDownload>;
  startDownload: (id: string) => void;
  /** Bumped whenever a job event arrives, so open pages can reload. */
  jobTick: number;
  lastJob: JobEvent | null;
  /** A newer version found by the startup check or the Settings button. */
  update: UpdateInfo | null;
  setUpdate: (u: UpdateInfo | null) => void;
}

export interface ModelDownload {
  got: number;
  total: number;
  error: string | null;
}

const Ctx = createContext<AppCtx | null>(null);
export const useApp = () => useContext(Ctx)!;

export default function App() {
  const [route, setRoute] = useState<Route>({ view: "inbox" });
  const [recordings, setRecordings] = useState<Recording[]>([]);
  const [pages, setPages] = useState<PageSummary[]>([]);
  const [categories, setCategories] = useState<Category[]>([]);
  const [settings, setSettings] = useState<Settings>({});
  const [info, setInfo] = useState<AppInfo | null>(null);
  const [models, setModels] = useState<ModelStatus[]>([]);
  const [cards, setCards] = useState<CardInfo[]>([]);
  const [toasts, setToasts] = useState<Toast[]>([]);
  const [jobTick, setJobTick] = useState(0);
  const [lastJob, setLastJob] = useState<JobEvent | null>(null);
  const [dragging, setDragging] = useState(false);
  const [update, setUpdate] = useState<UpdateInfo | null>(null);
  const [downloads, setDownloads] = useState<Record<string, ModelDownload>>({});
  const toastId = useRef(0);

  const toast = useCallback((text: string, kind: Toast["kind"] = "info") => {
    const id = ++toastId.current;
    setToasts((t) => [...t, { id, text, kind }]);
    setTimeout(() => setToasts((t) => t.filter((x) => x.id !== id)), kind === "error" ? 9000 : 4500);
  }, []);

  const refresh = useCallback(async () => {
    try {
      const [r, p, i, c] = await Promise.all([api.listRecordings(), api.listPages(), api.appInfo(), api.listCategories()]);
      setRecordings(r);
      setPages(p);
      setCategories(c);
      setInfo(i);
    } catch (e) {
      toast(errorText(e), "error");
    }
  }, [toast]);

  const refreshSettings = useCallback(async () => setSettings(await api.getSettings()), []);
  const refreshModels = useCallback(async () => setModels(await api.listModels()), []);

  const setSetting = useCallback(
    async (key: string, value: string) => {
      await api.setSetting(key, value);
      setSettings((s) => ({ ...s, [key]: value }));
    },
    [],
  );

  const startDownload = useCallback(
    (id: string) => {
      const m = models.find((x) => x.id === id);
      setDownloads((d) => ({ ...d, [id]: { got: 0, total: (m?.sizeMb ?? 0) * 1e6, error: null } }));
      api.downloadModel(id).catch((e) => setDownloads((d) => ({ ...d, [id]: { got: 0, total: 0, error: errorText(e) } })));
    },
    [models],
  );

  const reportImport = useCallback(
    (out: ImportOutcome[]) => {
      const added = out.filter((o) => o.result === "imported").length;
      const dupes = out.filter((o) => o.result === "duplicate").length;
      const failed = out.filter((o): o is Extract<ImportOutcome, { result: "failed" }> => o.result === "failed");
      if (added) toast(`Imported ${added} recording${added > 1 ? "s" : ""}. Transcribing now.`, "success");
      if (dupes && !added && !failed.length) toast("Already in your library.", "info");
      for (const f of failed) toast(`${f.name}: ${f.error}`, "error");
    },
    [toast],
  );

  const importFiles = useCallback(
    async (paths: string[]) => {
      if (!paths.length) return;
      try {
        reportImport(await api.importPaths(paths));
      } catch (e) {
        toast(errorText(e), "error");
      }
      refresh();
    },
    [refresh, reportImport, toast],
  );

  useEffect(() => {
    refresh();
    refreshSettings();
    refreshModels();
    api.scanCards().then(setCards).catch(() => {});
  }, [refresh, refreshSettings, refreshModels]);

  // Theme: the saved setting wins over the copy remembered in the browser.
  const theme = settings["ui.theme"] ?? null;
  const [, setThemeTick] = useState(0);
  useEffect(() => {
    if (theme) applyTheme(theme);
    return onSystemThemeChange(() => {
      applyTheme(theme ?? "system");
      setThemeTick((t) => t + 1);
    });
  }, [theme]);

  // Quiet update check shortly after start; failures (offline) stay silent.
  useEffect(() => {
    const t = setTimeout(() => {
      api
        .checkUpdate()
        .then((u) => {
          if (!u) return;
          setUpdate(u);
          toast(`Version ${u.version} is available. Install it from Settings.`, "info");
        })
        .catch(() => {});
    }, 4000);
    return () => clearTimeout(t);
  }, [toast]);

  // Backend events.
  useEffect(() => {
    const subs = [
      listen<JobEvent>("job", (e) => {
        const ev = e.payload;
        setLastJob(ev);
        setRecordings((rs) =>
          rs.map((r) => (r.id === ev.recordingId ? { ...r, status: ev.status, progress: ev.progress, error: ev.error } : r)),
        );
        if (ev.status === "ready" || ev.status === "error" || ev.status === "queued") {
          setJobTick((t) => t + 1);
          refresh();
        }
      }),
      listen("library-changed", () => refresh()),
      // Listened to here, not in Settings, so leaving Settings mid-download
      // never loses the result.
      listen<DownloadEvent>("model-download", (e) => {
        const d = e.payload;
        if (d.error === "Cancelled") {
          setDownloads((x) => {
            const n = { ...x };
            delete n[d.id];
            return n;
          });
          refreshModels();
        } else if (d.done && !d.error) {
          setDownloads((x) => {
            const n = { ...x };
            delete n[d.id];
            return n;
          });
          toast("Speech model ready. Queued recordings will start now.", "success");
          refreshModels();
        } else {
          setDownloads((x) => ({ ...x, [d.id]: { got: d.got, total: d.total, error: d.error } }));
          if (d.error) refreshModels();
        }
      }),
      listen("card-removed", () => {
        api.scanCards().then(setCards).catch(() => {});
      }),
      listen<CardInfo>("card-detected", (e) => {
        const c = e.payload;
        api.scanCards().then(setCards).catch(() => {});
        toast(
          c.newFiles > 0
            ? `Recorder card found at ${c.root} with ${c.newFiles} new recording${c.newFiles > 1 ? "s" : ""}.`
            : `Recorder card found at ${c.root}. Nothing new on it.`,
          "info",
        );
      }),
    ];
    return () => {
      subs.forEach((p) => p.then((un) => un()));
    };
  }, [refresh, refreshModels, toast]);

  // Drop audio files anywhere on the window.
  useEffect(() => {
    const un = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "over" || e.payload.type === "enter") setDragging(true);
      else if (e.payload.type === "leave") setDragging(false);
      else if (e.payload.type === "drop") {
        setDragging(false);
        importFiles(e.payload.paths);
      }
    });
    return () => {
      un.then((f) => f());
    };
  }, [importFiles]);

  const value = useMemo<AppCtx>(
    () => ({
      route,
      go: setRoute,
      recordings,
      pages,
      categories,
      settings,
      info,
      models,
      cards,
      refresh,
      refreshSettings,
      refreshModels,
      setSetting,
      toast,
      importFiles,
      reportImport,
      jobTick,
      lastJob,
      downloads,
      startDownload,
      update,
      setUpdate,
    }),
    [update, downloads, startDownload, route, recordings, pages, categories, settings, info, models, cards, refresh, refreshSettings, refreshModels, setSetting, toast, importFiles, reportImport, jobTick, lastJob],
  );

  return (
    <MantineProvider forceColorScheme={isDarkTheme(theme ?? "system") ? "dark" : "light"}>
      <Ctx.Provider value={value}>
        <div className="flex h-full text-[14px]">
          <Sidebar />
          <main className="flex-1 overflow-y-auto">
            {route.view === "inbox" && <Inbox />}
            {route.view === "tasks" && <TasksView />}
            {route.view === "settings" && <SettingsView />}
            {route.view === "page" && <PageView key={route.pageId} pageId={route.pageId} />}
          </main>
        </div>
        {dragging && (
          <div className="pointer-events-none fixed inset-3 z-50 flex items-center justify-center rounded-2xl border-2 border-dashed border-sky-400 bg-sky-50/80 text-lg font-medium text-sky-700">
            Drop audio to import it
          </div>
        )}
        <Toasts toasts={toasts} />
      </Ctx.Provider>
    </MantineProvider>
  );
}
