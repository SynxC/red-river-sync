import { Compass } from "lucide-react";

export function CuratorView() {
  return (
    <div className="rounded-2xl border border-white/[0.08] bg-white/[0.02] p-10 text-center space-y-3">
      <div className="w-11 h-11 rounded-xl bg-white/[0.05] border border-white/[0.08] flex items-center justify-center mx-auto">
        <Compass className="w-5 h-5 text-emerald-400" />
      </div>
      <h1 className="text-xl font-semibold tracking-tight text-white">
        Curator Mode
      </h1>
      <p className="text-sm text-zinc-400 max-w-md mx-auto leading-relaxed">
        Nexus update checking and local Squad Pack export (
        <span className="font-mono-tech text-zinc-300">manifest.json</span> +{" "}
        <span className="font-mono-tech text-zinc-300">configs/</span>) will be
        implemented in <span className="font-medium text-zinc-200">T8</span>.
      </p>
    </div>
  );
}
