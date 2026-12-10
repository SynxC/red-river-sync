import { useEffect } from "react";
import { AlertCircle, Loader2, X } from "lucide-react";

import { CuratorView } from "./components/CuratorView";
import { DropOverlay } from "./components/DropOverlay";
import { Header } from "./components/Header";
import { ModsView } from "./components/ModsView";
import { SettingsView } from "./components/SettingsView";
import { SyncView } from "./components/SyncView";
import { TitleBar } from "./components/TitleBar";
import { ToastStack } from "./components/ToastStack";
import { isTauriRuntime, tauriApi } from "./lib/tauri";
import { useAppStore } from "./store/useAppStore";

export default function App() {
  const activeTab = useAppStore((s) => s.activeTab);
  const initializing = useAppStore((s) => s.initializing);
  const lastError = useAppStore((s) => s.lastError);
  const clearError = useAppStore((s) => s.clearError);
  const initialize = useAppStore((s) => s.initialize);
  const handleNxmLink = useAppStore((s) => s.handleNxmLink);
  const handleModUpdateProgress = useAppStore((s) => s.handleModUpdateProgress);
  const handleDownloadsWatcherEvent = useAppStore(
    (s) => s.handleDownloadsWatcherEvent,
  );

  useEffect(() => {
    void initialize();

    if (!isTauriRuntime()) return;

    let disposed = false;
    const unlisteners: (() => void)[] = [];
    const register = (promise: Promise<() => void>) => {
      void promise.then((fn) => {
        if (disposed) {
          fn();
        } else {
          unlisteners.push(fn);
        }
      });
    };

    register(
      tauriApi.onNxmLinkReceived((link) => {
        void handleNxmLink(link);
      }),
    );
    register(
      tauriApi.onModUpdateProgress((progress) => {
        handleModUpdateProgress(progress);
      }),
    );
    register(
      tauriApi.onDownloadsWatcherEvent((event) => {
        void handleDownloadsWatcherEvent(event);
      }),
    );

    return () => {
      disposed = true;
      for (const unlisten of unlisteners) {
        unlisten();
      }
    };
  }, [
    initialize,
    handleNxmLink,
    handleModUpdateProgress,
    handleDownloadsWatcherEvent,
  ]);

  return (
    <div className="min-h-screen bg-[#0D0E12] text-zinc-100">
      <TitleBar />
      <Header />
      <DropOverlay />
      <ToastStack />

      <main className="max-w-4xl mx-auto px-6 pt-10 pb-20 space-y-6">
        {lastError && (
          <div className="rounded-2xl border border-rose-500/30 bg-rose-500/[0.07] px-4 py-3 flex items-start justify-between gap-3 text-xs text-rose-200">
            <div className="flex items-start gap-2.5 min-w-0">
              <AlertCircle className="w-4 h-4 text-rose-400 shrink-0 mt-0.5" />
              <span className="leading-relaxed break-words">{lastError}</span>
            </div>
            <button
              type="button"
              onClick={clearError}
              className="text-rose-300/70 hover:text-rose-100 transition cursor-pointer shrink-0"
              aria-label="Dismiss error"
            >
              <X className="w-4 h-4" />
            </button>
          </div>
        )}

        {initializing ? (
          <div className="rounded-2xl border border-white/[0.07] bg-white/[0.02] p-12 flex flex-col items-center justify-center gap-3 text-zinc-400">
            <Loader2 className="w-5 h-5 animate-spin text-emerald-400" />
            <span className="text-xs">Loading Red River Sync...</span>
          </div>
        ) : activeTab === "sync" ? (
          <SyncView />
        ) : activeTab === "mods" ? (
          <ModsView />
        ) : activeTab === "curator" ? (
          <CuratorView />
        ) : (
          <SettingsView />
        )}
      </main>
    </div>
  );
}
