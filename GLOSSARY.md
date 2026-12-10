# Red River Sync

Red River Sync keeps a co-op squad on identical mod versions, load order, merged assets, and configuration files for *Incursion Red River*.

## Language

**Squad Pack**:
A versioned collection of pinned **Mod Entries**, runtime requirements (**UE4SS**, **IRR Mod Merger**), and **Synced Configs** published as a manifest in a Git repository.
_Avoid_: Modlist, profile, bundle

**Mod Entry**:
A single mod tracked in a **Squad Pack**, specifying its source, pinned version, integrity hash, deployment rules, and whether it is a **Merge Input**.
_Avoid_: Package, plugin, item

**Curator**:
The squad member who tests mod updates, maintains tuned **Synced Configs**, and exports updated **Squad Pack** manifests.
_Avoid_: Admin, host, publisher

**Staging Area**:
The local directory outside the Steam game folder where downloaded archives are extracted and normalized before deployment.
_Avoid_: Cache, temp folder

**Deployment Ledger**:
The local record of every file placed into the game directory by Red River Sync, used for clean updates, uninstalls, and **Vanilla Mode**.
_Avoid_: State file, install log, manifest

**Synced Config**:
A mod or runtime configuration file (`.ini`, `.json`, `.lua`) distributed with a **Squad Pack** under either `always_sync` or `seed_once` policy.
_Avoid_: Settings file, preset

**Merge Input**:
A **Mod Entry** whose assets must be combined by **IRR Mod Merger** into a merged `.pak` rather than deployed standalone.
_Avoid_: Conflicting mod, patch mod

**Merge Fingerprint**:
A deterministic hash of the active **Merge Inputs** and their versions used to detect when a fresh merge is required.
_Avoid_: Merge hash, build hash

**UE4SS Requirement**:
The range of UE4SS versions a **Mod Entry** is known to work with, as declared by the **Curator**.
_Avoid_: UE4SS dependency, compatibility version

**Update Queue**:
An ordered list of missing or outdated **Mod Entries** that a squad member works through one Nexus download at a time to match the **Squad Pack**.
_Avoid_: Download list, batch update

**Vanilla Mode**:
A reversible state in which all files tracked by the **Deployment Ledger** are removed from the game directory while keeping the **Staging Area** intact.
_Avoid_: Safe mode, clean mode, uninstall
