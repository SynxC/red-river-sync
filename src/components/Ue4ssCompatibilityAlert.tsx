import { AlertTriangle, CheckCircle2 } from "lucide-react";

import { formatUe4ssRequirement } from "../lib/modHelpers";
import type {
  ModEntry,
  ModUe4ssCompatibility,
  Ue4ssCompatibilityReport,
} from "../types";

interface Ue4ssCompatibilityAlertProps {
  report: Ue4ssCompatibilityReport | null | undefined;
  mode: "sync" | "curator";
}

function IncompatibleRow({
  entry,
  showBadge,
}: {
  entry: ModUe4ssCompatibility;
  showBadge: boolean;
}) {
  if (entry.compatibility.status !== "incompatible") return null;

  return (
    <div className="px-4 py-2.5 flex flex-wrap items-center justify-between gap-2 text-xs">
      <div className="flex items-center gap-2 min-w-0">
        <span className="font-medium text-white truncate">
          {entry.mod_name}
        </span>
        {showBadge && (
          <span className="px-2 py-0.5 rounded-full bg-amber-500/15 text-amber-300 text-[10px] font-medium">
            Incompatible
          </span>
        )}
      </div>
      <div className="flex items-center gap-2 font-mono-tech text-[11px]">
        <span className="text-amber-300">
          Requires {formatUe4ssRequirement(entry.compatibility.requirement)}
        </span>
        <span className="text-zinc-600">·</span>
        <span className="text-zinc-400">
          Pinned {entry.compatibility.pinned_ue4ss}
        </span>
      </div>
    </div>
  );
}

export function Ue4ssRequirementPill({
  mod,
  compat,
  pinnedUe4ssVersion,
}: {
  mod: ModEntry;
  compat: ModUe4ssCompatibility | undefined;
  pinnedUe4ssVersion?: string;
}) {
  if (compat) {
    const status = compat.compatibility;
    const reqText = compat.requirement
      ? formatUe4ssRequirement(compat.requirement)
      : "";

    switch (status.status) {
      case "compatible":
        return (
          <span
            title={`Compatible with pinned UE4SS ${pinnedUe4ssVersion ?? ""}`}
            className="px-2 py-0.5 rounded-md border border-emerald-500/25 bg-emerald-500/10 text-emerald-300 font-mono-tech text-[10px]"
          >
            UE4SS {reqText}
          </span>
        );
      case "incompatible":
        return (
          <span
            title={`Incompatible: requires ${status.requirement}, pinned UE4SS is ${status.pinned_ue4ss}`}
            className="px-2 py-0.5 rounded-md border border-amber-500/35 bg-amber-500/15 text-amber-200 font-mono-tech text-[10px]"
          >
            UE4SS {formatUe4ssRequirement(status.requirement)} · Conflict
          </span>
        );
      case "unknown_version":
        return (
          <span
            title={`Pinned UE4SS "${pinnedUe4ssVersion ?? ""}" is not a stable semver version; cannot range-check`}
            className="px-2 py-0.5 rounded-md border border-amber-500/25 bg-amber-500/10 text-amber-300 font-mono-tech text-[10px]"
          >
            UE4SS {reqText} · Unknown
          </span>
        );
      case "invalid_requirement":
        return (
          <span
            title={`Invalid UE4SS Requirement: ${compat.requirement ?? ""}`}
            className="px-2 py-0.5 rounded-md border border-rose-500/30 bg-rose-500/15 text-rose-300 font-mono-tech text-[10px]"
          >
            UE4SS invalid
          </span>
        );
      case "undeclared":
        return (
          <span
            title="No UE4SS Requirement declared by Curator"
            className="px-2 py-0.5 rounded-md border border-white/10 bg-white/[0.04] text-zinc-400 font-mono-tech text-[10px]"
          >
            UE4SS undeclared
          </span>
        );
    }
  }

  if (mod.ue4ss_requirement) {
    return (
      <span
        title={
          mod.enabled
            ? "Declared UE4SS Requirement (pending compatibility check)"
            : "Disabled Mod Entry (not checked)"
        }
        className="px-2 py-0.5 rounded-md border border-white/[0.08] bg-white/[0.03] text-zinc-500 font-mono-tech text-[10px]"
      >
        UE4SS {formatUe4ssRequirement(mod.ue4ss_requirement)}
      </span>
    );
  }

  return null;
}

export function Ue4ssCompatibilityAlert({
  report,
  mode,
}: Ue4ssCompatibilityAlertProps) {
  if (!report || report.entries.length === 0) {
    return null;
  }

  const incompatibleEntries = report.entries.filter(
    (entry) => entry.compatibility.status === "incompatible",
  );
  const warningEntries = report.entries.filter(
    (entry) =>
      entry.compatibility.status === "undeclared" ||
      entry.compatibility.status === "unknown_version" ||
      entry.compatibility.status === "invalid_requirement",
  );

  // Sync View only shows the amber alert when at least one enabled dependent Mod Entry is incompatible.
  if (mode === "sync") {
    if (incompatibleEntries.length === 0) {
      return null;
    }

    return (
      <section className="rounded-2xl border border-amber-500/25 bg-amber-500/[0.06] px-5 py-4 space-y-3">
        <div className="flex items-start gap-3.5">
          <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
          <div className="text-xs space-y-1 min-w-0">
            <div className="font-medium text-amber-200">
              UE4SS Compatibility Conflict
            </div>
            <p className="text-zinc-300 leading-relaxed">
              {incompatibleEntries.length} enabled Mod Entr
              {incompatibleEntries.length === 1 ? "y declares" : "ies declare"}{" "}
              a UE4SS Requirement that excludes pinned UE4SS{" "}
              <span className="font-mono-tech text-white">
                {report.pinned_ue4ss_version}
              </span>
              . Ask your Curator to update the Squad Pack before launching co-op.
            </p>
          </div>
        </div>

        <div className="rounded-xl border border-white/[0.06] bg-black/25 divide-y divide-white/[0.05] overflow-hidden">
          {incompatibleEntries.map((entry) => (
            <IncompatibleRow
              key={entry.mod_id}
              entry={entry}
              showBadge={false}
            />
          ))}
        </div>
      </section>
    );
  }

  // Curator View shows incompatible conflicts, soft warnings (undeclared / unknown_version),
  // or a clean confirmation so the Curator sees any issues before pushing.
  const hasConflicts = incompatibleEntries.length > 0;
  const hasWarnings = warningEntries.length > 0;

  if (!hasConflicts && !hasWarnings) {
    return (
      <div className="rounded-xl border border-emerald-500/20 bg-emerald-500/[0.05] px-4 py-3 text-xs text-emerald-200 flex items-center gap-2.5">
        <CheckCircle2 className="w-4 h-4 text-emerald-400 shrink-0" />
        <span>
          All {report.entries.length} enabled UE4SS-dependent Mod Entr
          {report.entries.length === 1 ? "y is" : "ies are"} compatible with
          pinned UE4SS{" "}
          <span className="font-mono-tech text-white">
            {report.pinned_ue4ss_version}
          </span>
          .
        </span>
      </div>
    );
  }

  return (
    <div className="rounded-xl border border-amber-500/25 bg-amber-500/[0.06] p-4 space-y-3 text-xs">
      <div className="flex items-start gap-2.5">
        <AlertTriangle className="w-4 h-4 text-amber-400 shrink-0 mt-0.5" />
        <div className="space-y-1 min-w-0">
          <div className="font-medium text-amber-200">
            {hasConflicts
              ? "UE4SS Compatibility Conflict"
              : "UE4SS Compatibility Warnings"}
          </div>
          <p className="text-zinc-300 leading-relaxed">
            Checked {report.entries.length} enabled UE4SS-dependent Mod Entr
            {report.entries.length === 1 ? "y" : "ies"} against pinned UE4SS{" "}
            <span className="font-mono-tech text-white">
              {report.pinned_ue4ss_version}
            </span>
            .
            {hasConflicts
              ? " Resolve incompatible UE4SS Requirements before pushing this Squad Pack."
              : " Soft warnings do not block export, but declaring semver UE4SS Requirements helps protect the squad."}
          </p>
        </div>
      </div>

      <div className="rounded-lg border border-white/[0.06] bg-black/25 divide-y divide-white/[0.05] overflow-hidden">
        {incompatibleEntries.map((entry) => (
          <IncompatibleRow key={entry.mod_id} entry={entry} showBadge />
        ))}

        {warningEntries.map((entry) => {
          const isUnknown = entry.compatibility.status === "unknown_version";
          const isInvalid = entry.compatibility.status === "invalid_requirement";
          return (
            <div
              key={entry.mod_id}
              className="px-4 py-2.5 flex flex-wrap items-center justify-between gap-2"
            >
              <div className="flex items-center gap-2 min-w-0">
                <span className="font-medium text-zinc-200 truncate">
                  {entry.mod_name}
                </span>
                <span
                  className={`px-2 py-0.5 rounded-full text-[10px] font-medium ${
                    isInvalid
                      ? "bg-rose-500/15 text-rose-300"
                      : "bg-white/[0.06] text-zinc-300"
                  }`}
                >
                  {isInvalid
                    ? "Invalid Requirement"
                    : isUnknown
                      ? "Unknown UE4SS Version"
                      : "Undeclared"}
                </span>
              </div>
              <span className="font-mono-tech text-[11px] text-zinc-400">
                {isInvalid
                  ? entry.requirement ?? "invalid"
                  : isUnknown
                    ? `Requires ${formatUe4ssRequirement(entry.requirement ?? "")} · non-semver UE4SS`
                    : "No ue4ss_requirement set"}
              </span>
            </div>
          );
        })}
      </div>
    </div>
  );
}
