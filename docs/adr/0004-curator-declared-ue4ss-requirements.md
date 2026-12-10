# Curator-Declared UE4SS Requirements per Mod Entry

Each **Mod Entry** that depends on UE4SS (anything deployed to `ue4ss_mods` or `logic_mods`) may declare an optional `ue4ss_requirement` semver range in `manifest.json`, and the app refuses to install or update UE4SS while any enabled dependent mod's range excludes the pinned `ue4ss.version`. Neither UE4SS Lua mods nor Nexus Mods publish machine-readable UE4SS compatibility, so the **Curator** (who already tests mod updates before publishing) is the only reliable source of this knowledge. Enforcing it at manifest load blocks a broken combination for every squad member, not just the one who notices.

## Considered Options
- **Infer compatibility automatically** (e.g. from Nexus descriptions or file dates): rejected as unreliable; there is no structured data to infer from.
- **Let squad members choose their UE4SS version:** rejected because it breaks the core promise that everyone runs identical setups.
- **No check, trust the Curator:** rejected because a UE4SS bump silently breaking Lua mods is the most likely way a Squad Pack update goes wrong.

## Consequences
- The field is optional, so `schema_version` stays `1` and existing manifests remain valid; undeclared dependent mods produce a soft warning rather than a block.
- Non-semver UE4SS versions (experimental build tags) cannot be range-checked and are reported as unknown.
- The check only catches *declared* incompatibilities. Runtime breakage that the Curator didn't record still falls back to **Vanilla Mode** and a Curator fix.
