# AGENTS.md — PIPBONG Master Document

**Current version:** `0.8.402` (from `project(PIPBONG VERSION 0.8.402)` in `CMakeLists.txt` → `PipbongVersion.h` → `QCoreApplication::applicationVersion()`)

**Repository folder:** `Sbm1.0` (local workspace path; application is **PIPBONG**)

This is the **only development document** — AI handover, user quick start, development governance, version history, and implementation patterns. Append changelog entries to [§11](#11-changelog-and-version-history) under `[Unreleased]`. Do not create other doc files. The sole exception is **`README.md`** at the repo root: a user-facing GitHub landing page (feature highlights, install, quick start) that links back here for all development detail — keep it high-level and do not duplicate handover/procedure content into it.

---

## Table of Contents

1. [Project Overview](#1-project-overview)
2. [Stack and Dependencies](#2-stack-and-dependencies)
3. [Build and Run](#3-build-and-run)
   - [3.1 IDE / Cursor build workflow](#31-ide--cursor-build-workflow-mandatory--do-not-regress)
   - [3.2 No full rebuild / vcpkg lock prevention](#32-no-full-rebuild--vcpkg-lock-prevention-mandatory)
   - [3.7 User-facing Korean update log](#37-user-facing-korean-update-log)
   - [3.6 GitHub backup and release](#36-github-backup-and-release)
4. [Repository Map](#4-repository-map)
5. [Architecture and Key Subsystems](#5-architecture-and-key-subsystems)
6. [UX Flows](#6-ux-flows)
7. [JSON and Project Format](#7-json-and-project-format)
8. [Critical Implementation Patterns](#8-critical-implementation-patterns)
   - [8.21 Architecture stabilization roadmap (AI execution)](#821-architecture-stabilization-roadmap-mandatory--ai-execution)
9. [Development Governance](#9-development-governance)
   - [9.5 User preference profile (cumulative)](#95-user-preference-profile-cumulative--agents-only)
   - [9.6 Regression mistake log (오답노트)](#96-regression-mistake-log-오답노트--agents-only)
   - [9.7 Task close user summary](#97-task-close-user-summary-mandatory--agents-only)
10. [Versioning Policy](#10-versioning-policy)
11. [Changelog and Version History](#11-changelog-and-version-history)
12. [Risk and Legal Notices](#12-risk-and-legal-notices)
13. [Cursor Rules Summary](#13-cursor-rules-summary)

---

## 1. Project Overview

**PIPBONG** is a C++17 / Qt6 Windows desktop automation utility with a visual block workflow editor. It targets any application window by title — not a single game. There is **no Python** or external script runtime.

| Aspect                | Detail                                                                                                                                  |
| --------------------- | --------------------------------------------------------------------------------------------------------------------------------------- |
| **Purpose**           | Define automation “features” (macros) as ordered block workflows; capture screen templates; match images; simulate mouse/keyboard input |
| **Target OS**         | Windows 10/11 only (Win32 capture, `SendInput`, DWM APIs)                                                                               |
| **UI language**       | Korean in-app (`tr()`, `QStringLiteral`)                                                                                                |
| **Doc/code language** | English                                                                                                                                 |
| **Maintenance model** | 100% AI-maintained; human user directs work in Korean chat only                                                                         |

**Warning:** Automation may violate target application Terms of Service. Use at your own risk.

---

## 2. Stack and Dependencies

| Layer           | Technology                                                                               |
| --------------- | ---------------------------------------------------------------------------------------- |
| Language        | C++17                                                                                    |
| GUI             | Qt 6 Widgets                                                                             |
| Vision          | OpenCV 4 (`opencv_core`, `opencv_imgproc`, `opencv_imgcodecs`) — template matching       |
| Serialization   | nlohmann/json                                                                            |
| Platform        | Win32 (`user32`, `gdi32`, `dwmapi`) — `SendInput`, GDI BitBlt, DWM extended frame bounds |
| Package manager | [vcpkg](https://github.com/microsoft/vcpkg) via `vcpkg.json`                             |

**vcpkg dependencies** (`vcpkg.json`):

- `qtbase`
- `opencv4`
- `nlohmann-json`

**CMake:** 3.25+, Visual Studio 2022 generator (see `CMakePresets.json`).

---

## 3. Build and Run

### Requirements

- Windows 10/11
- Visual Studio 2022 (Desktop development with C++)
- CMake 3.25+
- vcpkg (toolchain path configured in `CMakePresets.json`)

### Configure and build (default — fast dev)

**Default for AI and daily work.** Dynamic DLL linking; **incremental** compiles (changed `.cpp` only). Dev builds **skip `windeployqt` on every link** (`PIPBONG_SKIP_WINDEPLOY=ON`) so no-change rebuilds stay ~3 s and single-file edits ~5 s.

#### First time on a machine (once)

```powershell
cmake --preset default
cmake --build build --config Release
.\scripts\deploy-qt.ps1
```

Run **`deploy-qt` once** after the first successful build (or when Qt/OpenCV DLLs beside the exe are missing). Do **not** run it after every incremental build.

#### Everyday incremental (default)

```powershell
.\scripts\build-release.ps1
```

Or **Ctrl+Shift+B** / `빌드.bat` (same script; kills running exe before link; clears stale vcpkg lock).

| Situation                                        | Typical time |
| ------------------------------------------------ | ------------ |
| One `.cpp` changed                               | ~5–15 s      |
| No source changes                                | ~3 s         |
| `CMakeLists.txt` version bump only               | ~seconds–1 min (`Application.cpp` + `UpdateChecker.cpp` only) |

Only run `cmake --preset default` when `build/CMakeCache.txt` is **missing** (first configure on a machine). CMake re-configures automatically on the next `--build` when `CMakeLists.txt` changes — **do not** run `--preset` again for version bumps or routine task close.

**Output:** `build/Release/PIPBONG.exe` — run from `build/Release/` (DLLs deployed via `deploy-qt`, not every build).

#### Deploy Qt DLLs (when needed)

```powershell
.\scripts\deploy-qt.ps1
```

Equivalent: `cmake --build build --config Release --target deploy-qt`

#### AI build policy

| When                                                  | Build?                                                | Command                                                                                                        |
| ----------------------------------------------------- | ----------------------------------------------------- | -------------------------------------------------------------------------------------------------------------- |
| **Task close** — C++/headers/`CMakeLists.txt` changed | **Yes** — incremental only (changed `.cpp` recompile) | **`.\scripts\build-release.ps1` only** (AI mandatory)                                                         |
| Task close — docs / rules / changelog only            | **No**                                                | —                                                                                                              |
| Mid-implementation (unless compile check needed)      | **No**                                                | —                                                                                                              |
| User explicitly asks mid-task (e.g. “빌드해줘”)       | **Yes**                                               | `.\scripts\build-release.ps1`                                                                                  |
| `build/` missing at close                             | Configure once inside script, then build              | `.\scripts\build-release.ps1` (runs `--preset` only when no `CMakeCache.txt`)                                  |
| **Version bump at task close**                        | **Yes** — backup + GitHub release (mandatory)         | `git commit` / `git push` then `scripts/create-github-release.ps1` — see [§3.6](#36-github-backup-and-release) |
| Build stuck >2 min / vcpkg lock                       | Recovery                                              | `.\scripts\recover-ide-build.ps1` then Reload Window                                                           |
| Ad-hoc distribution only (no version bump)            | Package ZIP                                           | `scripts/package-release.ps1`                                                                                  |

Before link, kill a running `PIPBONG.exe` only when a build is actually run (`LNK1104`).

### Distribution — dynamic DLL ZIP

Build and ship a **folder layout** (exe + Qt/OpenCV DLLs), not a single static executable.

```powershell
.\scripts\package-release.ps1
```

**Output:** `dist/PIPBONG-win64.zip` — extract to get a **`PIPBONG/`** folder with `PIPBONG.exe`, `README.txt`, `PIPBONG 실행.bat`, Qt plugin subfolders, and runtime DLLs only (unused vcpkg modules pruned).

**Local staging folder:** `dist/PIPBONG/` (same layout as inside the ZIP).

**GitHub release (mandatory on every version bump):** After each task-close version bump, run **`.\scripts\create-github-release.ps1`** (packages + publishes ZIP to **`Baegovda/PIPBONG`**, preserves prior releases). Prerequisite: commit and push source first — see [§3.6](#36-github-backup-and-release). In-app **파일 → 업데이트** downloads `PIPBONG-win64.zip` from that repo.

### Run

```powershell
.\build\Release\PIPBONG.exe
```

**One-click build (Windows):** double-click `빌드.bat` in the repo root, or in Cursor press **Ctrl+Shift+B** (default build task → `scripts/build-release.ps1`). Kills a running `PIPBONG.exe` before link when building.

**Distribution:** extract `dist/PIPBONG-win64.zip` and run `PIPBONG.exe` from that folder.

### Build pitfalls

- **LNK1104:** Kill any running `PIPBONG.exe` before linking (`build-release.ps1` does this).
- **10–30 min “full rebuild” / vcpkg lock:** CMake Tools configure ran in parallel with terminal build — see [§3.2](#32-no-full-rebuild--vcpkg-lock-prevention-mandatory). Run `.\scripts\recover-ide-build.ps1`, reload window, use Ctrl+Shift+B only.
- **Slow builds:** Do **not** run `cmake --preset default` when `build/CMakeCache.txt` exists. Version bump regenerates `PipbongVersion.h` and recompiles only `Application.cpp` + `UpdateChecker.cpp`.
- **Missing DLLs at runtime:** Run `.\scripts\deploy-qt.ps1` once — dev builds skip `windeployqt` every link.
- **vcpkg path:** Set **`VCPKG_ROOT`** (Kitware preset `$penv{VCPKG_ROOT}`) or copy `CMakeUserPresets.json.example` → `CMakeUserPresets.json` (gitignored). `build-common.ps1` auto-detects common install paths on first configure only.

#### Standards alignment (VS Code + CMake)

| Layer | PIPBONG | Microsoft / industry norm |
| ----- | ------- | ------------------------- |
| Build system | **CMake** + **CMakePresets.json** v6 | Standard for C++/Qt/vcpkg |
| Machine-specific toolchain | **`VCPKG_ROOT`** or **`CMakeUserPresets.json`** | Standard (not hardcoded paths in repo presets) |
| IDE build | **`tasks.json`** default build + F5 **Build and Run** task (`Start-Process`) | [VS Code tasks](https://code.visualstudio.com/docs/editor/tasks) — daily run is a **task**, not a debugger launch |
| IntelliSense | **`c_cpp_properties.json`** + `CMAKE_EXPORT_COMPILE_COMMANDS` | Standard **C/C++** extension layout |
| Daily driver | **`cmake.enabled: false`** + `build-release.ps1` + F5 → `tasks.test` | **Valid alternative** to [CMake Tools Quick Start](https://code.visualstudio.com/docs/cpp/cmake-quickstart); avoids vcpkg lock and CodeLLDB F5 hang |

**Not the default Microsoft tutorial path:** CMake Tools as the primary F5/configure driver, or F5 = **Debug: Start Debugging** (CodeLLDB). Those hang or reconfigure. **PIPBONG daily F5 is always** `workbench.action.tasks.test` → **Build and Run** → `Start-Process` (see [F5 section](#f5-daily-run-mandatory--no-debugger) and `.cursor/rules/f5-build-and-run.mdc`).

#### What to use

| Action              | Command / UI                                                     |
| ------------------- | ---------------------------------------------------------------- |
| **Build**           | **Ctrl+Shift+B**, `빌드.bat`, or `.\scripts\build-release.ps1`   |
| **Run**             | **F5** → task **Build and Run PIPBONG (Release)** (`scripts/build-and-run.ps1` — build + `Start-Process`; **not** Run and Debug play button) |
| **Binary**          | `build/Release/PIPBONG.exe` (working directory `build/Release/`) |
| **Task close (AI)** | `.\scripts\build-release.ps1` only                               |
| **Recovery**        | `.\scripts\recover-ide-build.ps1` then **Developer: Reload Window** |

`build-release.ps1` (via `build-common.ps1`): clears stale `vcpkg-running.lock`, kills stuck cmake/vcpkg when needed, runs `cmake --preset default` **only** if `build/CMakeCache.txt` is missing, then `cmake --build build --config Release --target PIPBONG`.

#### Required tracked `.vscode/` files (recovery source of truth)

These files **must** remain in git (see `.gitignore` whitelist). They are **not** optional local-only config.

| File                      | Purpose                                                                         |
| ------------------------- | ------------------------------------------------------------------------------- |
| `.vscode/tasks.json`      | **`Build Release`** (default build); **`Build and Run PIPBONG (Release)`** (default **test** = F5) |
| `.vscode/launch.json`     | **`configurations: []`** — empty; daily F5 must not attach a debugger |
| `.vscode/settings.json`   | CMake Tools fully off; `pipbong.f5BuildAndRun: true`; `debug.openDebug: neverOpen`; `C_Cpp.default.compileCommands` |
| `.vscode/c_cpp_properties.json` | MSVC C++17 IntelliSense (`compile_commands.json` when generated) |
| `.vscode/extensions.json` | Recommend **C/C++** + **CMake Tools** (optional); CodeLLDB may be installed but **must not** drive F5 |

**Critical:** Without full CMake-off settings, CMake Tools may run **configure → vcpkg → qtbase** on F5 or open (10–30 minutes) and show **“A CMake task is already running”** (exit -1) or **`vcpkg-running.lock` waiting…**.

#### Do not use for daily dev

- CMake Tools status-bar **[Configure]** / **[Build]** as the primary build path
- Launch configs with `"type": "cmake"` or `preLaunchTask: "CMake: build …"`
- Separate **`build-clangd/`** tree (IntelliSense noise; excluded in `settings.json`)
- F5 = **Debug: Start Debugging** / CodeLLDB / any non-empty `launch.json` daily-run config
- Placeholder `launch.json` (`<your program>`) or re-gitignoring entire `.vscode/`

#### F5 daily run (mandatory — no debugger)

**Verified 2026-07-10 (v0.8.82).** Running `dist/PIPBONG/PIPBONG.exe` or `build/Release/PIPBONG.exe` directly is fast. If F5 is slow after a quick build, the gap is **debugger attach**, not app startup.

| Layer | Required behavior |
|-------|-------------------|
| Key | **F5** |
| Command | `workbench.action.tasks.test` when **`config.pipbong.f5BuildAndRun`** is true in this workspace (`.vscode/settings.json`) |
| Task | **`Build and Run PIPBONG (Release)`** (`group.kind: test`, `isDefault: true`) |
| Script | `scripts/build-and-run.ps1` → incremental build + `Start-Process` |
| Success | Terminal prints **`Started PIPBONG.exe`** immediately after build |
| Failure | Blank terminal, `codelldb-launch.exe`, or a **Debug PIPBONG** tab |

**Cursor user keybindings** (written by `scripts/fix-pipbong-cursor-f5.ps1`):

1. Unbind F5 / Ctrl+F5 from debug commands **only when** `config.pipbong.f5BuildAndRun` (this workspace).
2. Bind F5 → `workbench.action.tasks.test` with the same `when` clause.
3. Other Cursor windows (other projects) keep their own F5 / debug bindings — dual-project safe (v0.8.224+).
4. After writing keybindings: **Developer: Reload Window** (required once).

**Hard ban:** Do **not** gate F5 with `when: workspaceFolder =~ /Sbm1\.0/i` (folder rename breaks the clause). Use **`config.pipbong.f5BuildAndRun`** instead.

**Hard ban:** Do **not** put `type: "lldb"` / **Debug PIPBONG** configs back into `launch.json` for daily use. Keep `"configurations": []`.

Always-applied rule: `.cursor/rules/f5-build-and-run.mdc`.

#### Recovery checklist (IDE build / F5 broken)

1. `.\scripts\recover-ide-build.ps1` (local stale lock + `.vscode/` restore + F5 fix; optional `-KillGlobalBuildProcesses` only when no other project is building).
2. **Developer: Reload Window** in Cursor.
3. Confirm full CMake-off keys, `pipbong.f5BuildAndRun: true`, empty `launch.json` configurations.
4. **Do not** click CMake status-bar **[Configure]** / **[Build]**.
5. `.\scripts\build-release.ps1` — expect ~3 s (no changes) or ~5–15 s (one `.cpp`).
6. F5 → terminal must show **`Started PIPBONG.exe`**; if Qt DLL error, run `.\scripts\deploy-qt.ps1` once.

#### F5 hangs after Build Release / blank terminal (CodeLLDB)

**Symptom:** Build finishes quickly (`OK: build\Release\PIPBONG.exe`), then the terminal stays blank for many seconds (CodeLLDB pane / “Debug …” tab). Direct exe run is fast.

**Cause:** F5 ran **Debug: Start Debugging** (CodeLLDB symbol load). Often because F5 was gated with a `when` clause that did not match, or `launch.json` still had an `lldb` config.

**Fix:**

1. `.\scripts\fix-pipbong-cursor-f5.ps1`
2. Confirm `.vscode/launch.json` has `"configurations": []`
3. **Developer: Reload Window**
4. F5 → must print **`Started PIPBONG.exe`**

#### Dual Cursor windows (parallel projects)

**Status:** Policy added 2026-07 (v0.8.224). Run **`.\scripts\ensure-dev-isolation.ps1`** once in the PIPBONG Cursor window after opening this folder.

| Layer | PIPBONG isolation |
|-------|-------------------|
| Workspace | Open **`PIPBONG`** folder in its **own** Cursor window — not a multi-root workspace with another project |
| Build tree | `PIPBONG/build/` only — never share `build/` with another repo |
| CMake Tools | **Off** in `.vscode/settings.json` — build via `build-release.ps1` / Ctrl+Shift+B only |
| vcpkg lock | `build-common.ps1` **waits** on this repo's lock; does **not** kill global `cmake`/`vcpkg` (other window safe) |
| F5 | `fix-pipbong-cursor-f5.ps1` binds F5 → Build and Run **only when** `pipbong.f5BuildAndRun` (this workspace) |
| Recovery | `recover-ide-build.ps1` default = local; `-KillGlobalBuildProcesses` kills cmake/vcpkg/msbuild machine-wide |
| Qt run | `build-and-run.ps1` auto-runs `deploy-qt.ps1` when `platforms/qwindows.dll` is missing |
| CMake cache | Auto-clears `build/` when `PIPBONG_SOURCE_DIR` in cache ≠ current folder (folder rename) |

**Still shared (cannot isolate from PIPBONG repo alone):** machine `VCPKG_ROOT`, vcpkg binary cache, simultaneous **first configure** in two vcpkg-manifest projects — stagger configure if both are cold.

**Other project's checklist (human):** separate `build/`, disable `cmake.configureOnOpen`, do not run configure in both windows at once.

#### F5 shows “CMake: Run Without Debugging” / Qt platform plugin error (dual Cursor)

**Symptom:** F5 runs **CMake: Run Without Debugging**; MSVC dialog: *no Qt platform plugin could be initialized* on `build\Debug\Qt6Cored.dll`. Often after CMake Tools + F5 in another Cursor window.

**Fix:**

1. `.\scripts\fix-pipbong-cursor-f5.ps1` + `.\scripts\ensure-dev-isolation.ps1` (workspace-gated F5 → Build and Run task).
2. **Developer: Reload Window**.
3. Do **not** use `build/Debug/` for daily runs. F5 auto-deploys Release Qt when `platforms/qwindows.dll` is missing.

Cursor rules: `.cursor/rules/f5-build-and-run.mdc`, `.cursor/rules/ide-build-workflow.mdc`, `.cursor/rules/no-full-rebuild.mdc` (always applied).

### 3.2 No full rebuild / vcpkg lock prevention (mandatory)

**Status:** Policy added 2026-07 after a small code edit triggered CMake Tools configure + `vcpkg-running.lock` wait (~30 minutes).

#### Root cause

| Failure | Mechanism |
|---------|-----------|
| 10–30 min “build” | CMake Tools **configure** re-runs vcpkg manifest (qtbase) while another cmake holds `vcpkg-running.lock` |
| Exit -1 / “task already running” | Parallel CMake Tools **[Configure]** + terminal `cmake --build` or AI `cmake --preset` |
| AI runs `--preset` every task | Unnecessary reconfigure when `build/CMakeCache.txt` already exists |

#### Mandatory commands

| Who | Build | First configure | Recovery |
|-----|-------|-----------------|----------|
| Human | Ctrl+Shift+B / `빌드.bat` / `.\scripts\build-release.ps1` | Automatic in script when `build/CMakeCache.txt` missing | `.\scripts\recover-ide-build.ps1` |
| AI | `.\scripts\build-release.ps1` **only** | Same — **never** `cmake --preset` if `build/` exists | Same |

#### Script roles

| Script | Role |
|--------|------|
| `scripts/build-common.ps1` | `Clear-StaleVcpkgLock`, `Stop-StuckConfigureProcesses`, `Prepare-IncrementalBuildEnvironment`, `Ensure-BuildTreeConfigured` |
| `scripts/build-release.ps1` | Canonical incremental build; `--target PIPBONG`; no windeployqt per link |
| `scripts/recover-ide-build.ps1` | One-click recovery for humans and AI |

#### AI hard bans

- `cmake --preset default` when `build/CMakeCache.txt` exists
- Raw `cmake --build` without `build-release.ps1` (skips lock recovery)
- Re-enabling CMake Tools or adding `CMake: *` tasks/launch configs
- Parallel cmake configure (IDE + terminal + agent)
- Second CMake tree (`build-clangd/`)

If a build exceeds **~2 minutes** with no new vcpkg dependency: **stop**, run recovery, reload window.

Cursor rule: `.cursor/rules/no-full-rebuild.mdc`.

### 3.7 User-facing Korean update log

**Status:** Added 2026-07. User-visible version history lives in **`UpdateLog/update_log.md`** (Korean), linked from **`README.md`**. Pattern matches [TrafficMonitor `UpdateLog/update_log.md`](https://github.com/Baegovda/TrafficMonitor/blob/master/UpdateLog/update_log.md).

| Artifact | Language | Audience | Updated when |
|----------|----------|----------|--------------|
| `AGENTS.md` §11 | English | AI / developers | Every task (`[Unreleased]` → version section at bump) |
| `UpdateLog/update_log.md` | **Korean** | GitHub users / release notes | **Every version bump** — append to current patch-decade block or open new block |
| `README.md` | Korean | Landing page | Link to update log; no per-version duplication |

#### Grouping (mandatory format)

User-facing log uses **patch-decade blocks** within the same `major.minor` line:

| Rule | Example |
|------|---------|
| Header | `## v0.8.60–0.8.69 (2026/07/08 – 2026/07/09)` — patch tens digit `6` → `.60`–`.69` |
| Date | Single day if one release; `YYYY/MM/DD – YYYY/MM/DD` when the block spans multiple days |
| New patch in same block | **Append** Korean bullets under the existing block's **추가** / **변경** / **수정** / **제거** — do **not** add a new `## v0.8.65` header |
| First patch in next block | New header at top, e.g. `v0.8.70` → `## v0.8.70–0.8.79` |
| `0.8.0`–`0.8.9` | Block `v0.8.0–0.8.9` (not `v0.8.00–0.8.09`) |

`AGENTS.md` §11 stays **one section per patch version** (English, developer detail). Only `UpdateLog/update_log.md` is grouped.

#### At every version bump (mandatory)

1. Finish English bullets in `AGENTS.md` §11 and move into `## [x.y.z] - YYYY-MM-DD`.
2. Update **`UpdateLog/update_log.md`**: if the new version is in the **current top block** (same patch decade), append Korean bullets there; otherwise add a new `## vX.Y.A–X.Y.B` section at the **top** (below the intro `---`).
3. Write **user-facing Korean** — no file names, class names, or JSON keys unless shown in the UI. Use in-app terms (`기능 편집`, `누를 동안`, …).
4. Optional bulk regroup from §11 draft: `python scripts/regroup-update-log.py` after large backfills — **always review Korean**; routine bumps append manually.
5. Dev-only changes (build scripts, agent rules): one-line Korean note e.g. _(사용자 인터페이스 변경 없음)_ plus brief **변경** if user-relevant.

**Do not** finish a version bump without updating `UpdateLog/update_log.md`.

### 3.6 GitHub backup and release

**Single repository:** **`Baegovda/PIPBONG`** — source code, git history, and GitHub Releases (ZIP) all live here. Legacy **`Baegovda/PIPBONG-releases`** is obsolete; delete it once (see below).

#### Mandatory on every version bump (task close)

Whenever an AI task closes with a **version bump** (`CMakeLists.txt` `project(PIPBONG VERSION …)` incremented per [§10](#10-versioning-policy)), **always** run backup **and** release in the same task — do not wait for the user to ask.

| Step | Action                                                                                                                                                                |
| ---- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1    | Finish code/docs, changelog, and version bump ([§10](#10-versioning-policy))                                                                                          |
| 2    | Incremental Release build when C++/headers/`CMakeLists.txt` changed (`.\scripts\build-release.ps1` only); skip for docs/rules-only |
| 3    | **Backup:** `git add` (tracked sources only — not `build/`), `git commit`, `git push origin main` on **`Baegovda/PIPBONG`**                                           |
| 4    | **Release:** `.\scripts\create-github-release.ps1` (runs `package-release.ps1`, uploads `dist/PIPBONG-win64.zip`, tag `vX.Y.Z`, preserves prior releases)               |

**Prerequisites:** [GitHub CLI](https://cli.github.com/) (`gh auth login` once). Remote: `https://github.com/Baegovda/PIPBONG.git`.

**Do not** finish a version-bump task with only local commits or only `[Unreleased]` changelog — push and publish the matching GitHub Release every time.

#### Ad-hoc (user phrase — same commands)

| User says (Korean)           | AI action                                                                          |
| ---------------------------- | ---------------------------------------------------------------------------------- |
| **백업해줘**                 | `git add` / `git commit` / `git push origin main` on **`Baegovda/PIPBONG`**        |
| **릴리즈 해줘**              | `scripts/create-github-release.ps1` only (package + publish)                       |
| **백업하고 릴리즈까지 해줘** | Commit + push + `create-github-release.ps1` (same as mandatory version-bump close) |

**Release script:** `scripts/create-github-release.ps1` reads version from `CMakeLists.txt`, runs `package-release.ps1`, uploads `dist/PIPBONG-win64.zip` to **`Baegovda/PIPBONG`** Releases, then preserves prior releases (latest only visible).

**In-app update:** `PipbongVersion.h.in` → `PIPBONG_UPDATE_GITHUB_REPO` = `Baegovda/PIPBONG`; asset `PIPBONG-win64.zip` (`UpdateChecker.cpp`).

**Delete legacy `PIPBONG-releases` repo (one-time):** requires `delete_repo` scope — `gh auth refresh -h github.com -s delete_repo`, then `gh repo delete Baegovda/PIPBONG-releases --yes`. Or delete from GitHub **Settings → Danger zone** on that repo.

---

## 4. Repository Map

```
Sbm1.0/                        # repo root (local workspace)
├── AGENTS.md                  # this file — sole project documentation
├── CMakeLists.txt             # version source of truth, source list
├── CMakePresets.json          # VS2022 + vcpkg preset
├── vcpkg.json                 # dependency manifest
├── 빌드.bat                   # one-click Release build → scripts/build-release.ps1
├── UpdateLog/
│   └── update_log.md          # user-facing Korean changelog (linked from README.md)
├── scripts/
│   ├── build-common.ps1       # stale vcpkg lock + stuck cmake/vcpkg helpers (sourced by build-release)
│   ├── build-release.ps1      # canonical incremental Release build (IDE + AI task close)
│   ├── build-and-run.ps1      # F5: build-release + Start-Process PIPBONG.exe
│   ├── run-policy-sim.ps1     # build PIPBONGPolicySim only + run (manual)
│   ├── run-workflow-dry-run.ps1  # build PIPBONGWorkflowDryRunSim + run (manual, §8.21 R6)
│   ├── run-policy-sim-postbuild.ps1  # POST_BUILD hook: run sim after PIPBONG link
│   ├── analyze-app-stutter.ps1  # summarize app-stutter/latest.md
│   ├── analyze-live-session.ps1 # tail live-session/latest.log
│   ├── recover-ide-build.ps1  # IDE recovery (local default; optional -KillGlobalBuildProcesses)
│   ├── ensure-dev-isolation.ps1  # dual-Cursor setup: settings check, F5 fix, deploy-qt if needed
│   ├── fix-pipbong-cursor-f5.ps1  # workspace-gated F5 -> Build and Run (config.pipbong.f5BuildAndRun)
│   ├── sync-update-log.py     # optional §11 → per-version draft (grouping is manual)
│   ├── regroup-update-log.py  # merge existing update_log into patch-decade blocks
│   ├── deploy-qt.ps1          # Qt + vcpkg runtime DLLs beside build/Release
│   ├── package-release.ps1    # build + deploy + dist/PIPBONG-win64.zip
│   ├── create-github-release.ps1
│   └── fetch-poe2db-ko-names.py  # regenerate EconomyNameKoData.inc
├── .vscode/                   # tracked IDE workflow — tasks, launch, settings (see §3.1)
│   ├── tasks.json             # Ctrl+Shift+B → build-release.ps1
│   ├── launch.json            # configurations: [] — F5 must not attach a debugger
│   ├── settings.json          # cmake.enabled: false
│   └── extensions.json
├── .cursor/rules/             # always-applied Cursor agent rules
└── src/
    ├── main.cpp               # DPI awareness before QApplication
    ├── app/                   # Application, MainWindow, HotkeyManager
    ├── model/                 # Project, Feature domain models
    ├── core/
    │   ├── capture/           # ScreenCapture — window find, multi-strategy capture
    │   ├── vision/            # ImageMatcher — OpenCV template matching
    │   ├── input/             # InputSimulator, HotkeyBinding
    │   ├── poeninja/          # PoeNinjaClient — PoE2 economy API (calculator)
    │   └── workflow/          # Engine, blocks, execution context
    ├── storage/               # JsonSerializer — project JSON I/O
    └── ui/                    # Feature list, workflow editor, block editors, overlay
        ├── calculator/        # SpreadsheetModel, CalculatorDialog (poe.ninja 시세 계산기)
        └── memo/              # MemoDialog — profile-scoped notepad
        └── editors/
            ├── ScreenRegionOverlay.*   # Win32 screen-region picker (mandatory pattern)
            ├── ImageFindEditor.*       # template capture, ROI, match test
            ├── BlockEditorDialog.*     # modal block editor host
            └── ...
```

### Path reference

| Path                                   | Purpose                                                                     |
| -------------------------------------- | --------------------------------------------------------------------------- |
| `src/app/`                             | `Application`, `MainWindow`, menus, auto-save, run/stop, shutdown           |
| `src/core/capture/`                    | `ScreenCapture` — window find, PrintWindow/BitBlt fallbacks, DPI mapping    |
| `src/core/vision/`                     | `ImageMatcher` — `PreparedTemplate`, multi-scale matching, NMS              |
| `src/core/input/`                      | `InputSimulator` — mouse/keyboard via Win32; `HotkeyBinding`                |
| `src/core/workflow/`                   | `WorkflowEngine`, `Workflow`, `ExecutionContext`, block types               |
| `src/core/poeninja/`                   | `PoeNinjaClient` — unofficial poe.ninja PoE2 Currency Exchange API          |
| `src/ui/calculator/`                   | `CalculatorDialog`, `SpreadsheetModel` — 시세 계산기 (workflow-independent) |
| `src/core/diagnostics/`                | `SystemCpuSampler`, `ProcessCpuSampler`, `CpuSpikeDetector`, `CpuMonitorWorker`, `CrashReporter` |
| `src/ui/diagnostics/`                  | `SpikeWatchDialog` — CPU 스파이크 감시; `CrashReportDialog` — crash report viewer |
| `src/ui/memo/`                         | `MemoDialog` — 프로필별 메모장 |
| `src/storage/ProfileMemoStore.*`       | Per-profile `memo.txt` read/write |
| `src/ui/`                              | `FeatureListPanel`, `WorkflowEditorPanel`, `BlockListWidget`, editors       |
| `src/ui/editors/ScreenRegionOverlay.*` | Win32 overlay for in-game template capture                                  |
| `src/storage/`                         | `JsonSerializer`                                                            |
| `src/model/`                           | `Project`, `Feature`                                                        |

---

## 5. Architecture and Key Subsystems

### 5.1 Application layer (`src/app/`)

- **`Application`**: Qt app subclass; sets org/name/version; imports prior-install project + settings on first launch; exposes `dataDirectory()`, `autoSaveFilePath()`, `ensureDpiAwareness()`.
- **`MainWindow`**: Main UI shell — target window title, feature list, workflow editor, run control, exit/shutdown (`prepareForShutdown` stops worker, dismisses overlays, flush auto-save).
- **`HotkeyManager`**: Global hotkeys via `RegisterHotKey` / `WM_HOTKEY` on a hidden message-only Win32 host; restores previous foreground window before running workflow (no focus steal to PIPBONG).

### 5.2 Screen capture (`ScreenCapture`)

- Finds target window by title; stores `HWND`.
- **DWM extended frame bounds** for accurate borderless/windowed game window rect.
- **Multi-strategy capture:** PrintWindow, screen BitBlt, full-screen crop (GPU-rendered game fallback).
- **Search areas:** `FullScreen`, `TargetWindow`, `CustomRegion`; legacy `ScreenPercent` loads as `CustomRegion` with window-relative %.
- **Physical vs logical pixels:** `capturePhysicalRect`, `getTargetWindowScreenRect`, Win32 `PhysicalToLogicalPointForPerMonitorDPI` / `LogicalToPhysicalPointForPerMonitorDPI`.

### 5.3 Vision (`ImageMatcher`)

- `PreparedTemplate`: cached BGR + grayscale.
- `MatchOptions`: threshold (default 0.85), `multiScale` (default false), `minScale`/`maxScale` (default 0.9–1.1).
- `MatchResult`: location, center, matched size, confidence, scale.
- **Selection policy:** When multiple hits exceed threshold, choose **top-leftmost** (smallest Y, then X), not highest confidence; overlapping duplicates suppressed via NMS.
- `findAllTemplates` for match-test UI.

### 5.4 Input (`InputSimulator`, `HotkeyBinding`)

- Mouse clicks (left/right/middle, count, client vs screen coords).
- Keyboard via virtual key + modifiers (`SendInput`); modifier press/release guarded by `GetAsyncKeyState` so physically held keys are not cleared when a workflow loop ends ([§8.6](#86-physical-keyboard-state-during-workflow-runs-mandatory--do-not-regress)).
- Client-coordinate clicks on target `HWND` use `SendMessage`; feature hotkeys use low-level hooks that swallow consumed events.
- Feature hotkeys serialized under feature `hotkey` in JSON; duplicate-binding warning in UI.

### 5.5 Workflow engine

- **Block types (UI):** `ImageFind`, `Click`, `KeyPress`, `Wait`, `Text`. Workflow **구간 반복** uses `workflow.loopRegions` (not a block type).
- **`WorkflowEngine`**: Runs workflow on **`QThread` worker**; emits `started`, `blockStarted`, `blockFinished` (with ImageFind match confidence + preview pixmap), `logMessage`, `finished`.
- **`ExecutionContext`**: Stop flag, last match point/confidence/preview, logging callback.
- **ImageFind execution:** Poll loop until match, timeout, or stop; sets last match for subsequent `Click` blocks (`LastMatch` target).

### 5.6 UI

- **Profile list:** Unlimited profiles; manual select, drag reorder, edit linked **주 대상 창** and optional **서브 대상 창** (e.g. launcher) per profile; **foreground-window auto-switch** uses a single **`ForegroundWindowMonitor`** (`EVENT_SYSTEM_FOREGROUND` WinEvent only — no poll timer): `ForegroundWindowState` → `ProfileForegroundResolver::resolve` (process path, then title binding) → `MainWindow::applyProfileSwitchFromForegroundState` / `executeProfileSwitch` when the resolved profile differs; Alt+Tab defers linked switches until Alt is released; PIPBONG foreground and shell transient windows are ignored. Feature runs pick the effective capture target from the focused window (sub title when it matches, otherwise main) via `MainWindow::resolveEffectiveTargetTitleW`.
- **Feature list:** Create/delete/rename features; hotkey binding (button, double-click, context menu).
- **Workflow editor:** Block list with drag-and-drop reorder; per-type **블록 추가** buttons (템플릿 매칭, 마우스, 키보드, 딜레이); template thumbnails (48×48); block editors in `BlockEditorDialog`.
- **ImageFind editor:** ROI preview, match test, screen capture overlay, `CaptureConfirmDialog`.
- **Run feedback:** ImageFind match confidence and cropped match thumbnail appear in the workflow block list row (**매칭 점수**, **매칭** columns) during execution.

### 5.7 Persistence

| Item                    | Location                                                                                                                                                                                                                                                                                                                     |
| ----------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Active profile manifest | `%LOCALAPPDATA%/PIPBONG/PIPBONG/profiles/manifest.json` (`activeProfileId`, `defaultProfileId`, unlimited profile list)                                                                                                                                                                                                      |
| Profile project file    | `%LOCALAPPDATA%/PIPBONG/PIPBONG/profiles/{profileId}/project.json` via `ProfileManager`                                                                                                                                                                                                                                      |
| Profile package mirror  | `%LOCALAPPDATA%/PIPBONG/PIPBONG/profiles/{profileId}.pipbong` — ZIP archive of the profile workspace (`project.json`, `templates/`, `profile-settings.json`, optional `linked-target-icon.png`); updated on debounced auto-save / shutdown; unpacked when workspace is missing (`ProjectPackage`, `ProfileManager`) |
| Profile settings file   | `%LOCALAPPDATA%/PIPBONG/PIPBONG/profiles/{profileId}/profile-settings.json` for profile-scoped execution options (`autoSelectRunningFeature`, `pinTargetWindowToScreenCenter`, `imageFindCaptureMode`, `runWithoutTargetWindow`, `linkedTargetProcessPath` for persisted target-program icon when the window is not running, `subTargetWindowTitle` / `subLinkedTargetProcessPath` for an optional secondary detection window such as a game launcher, `triggerArmedFeatureIds` for trigger-mode features left monitoring across restart/profile switch) |
| Linked target icon      | `%LOCALAPPDATA%/PIPBONG/PIPBONG/profiles/{profileId}/linked-target-icon.png` — cached exe icon when the linked program is uninstalled or not running (`ProfileManager::cacheLinkedTargetIcon`) |
| Templates               | `%LOCALAPPDATA%/PIPBONG/PIPBONG/profiles/{profileId}/templates/*.png`                                                                                                                                                                                                                                                        |
| Manual save/open        | File menu; last path in `QSettings` key `project/lastFile`                                                                                                                                                                                                                                                                   |
| Debounce                | 800 ms after edits; also on window close                                                                                                                                                                                                                                                                                     |
| Global program settings | `QSettings` — app-wide settings such as `program/launchAtWindowsStartup`, `program/closeToTray`, `program/runAsAdministrator`, `program/autoInstallUpdates`, `program/updateCheckIntervalMinutes`, `program/logMaxLines`, `program/focusTargetWindowOnProfileSelect`, and `program/pointerFeedback/click/*`; bottom **설정** button opens program settings dialog                               |
| Calculator sheet        | `QSettings` — `calculator/sheet_v1` (JSON cell array), `calculator/lastLeague`, `calculator/geometry`                                                                                                                                                                                                                        |
| CPU spike watch         | `QSettings` — `spikewatch/geometry`, `spikewatch/sectionSplitter`, `spikewatch/intervalMs`, thresholds, `topN`, `deltaMargin` (not in `project.json`)                                                                                                                                                                    |
| Profile memo            | `%LOCALAPPDATA%/PIPBONG/PIPBONG/profiles/{profileId}/memo.txt` — plain UTF-8 text per profile; included in `.pipbong` package mirror; dialog placement in `QSettings` `memo/placement/*` (legacy `memo/geometry`); per-profile open/closed state in `memo/open/{profileId}`                                                                                                                                          |
| Crash reports           | `%LOCALAPPDATA%/PIPBONG/PIPBONG/crash/{timestamp}/` — `report.txt`, `recent_log.txt`, optional `crash.dmp`; `pending.txt` in crash root triggers startup dialog until dismissed                                                                                                                                                                                                               |

### 5.8 poe.ninja economy calculator

- **Entry:** bottom **계산기** button (left of **설정**); modeless `CalculatorDialog`.
- **`PoeNinjaClient`:** `GET /poe2/api/data/index-state` then `GET /poe2/api/economy/exchange/{version}/overview?league={DisplayName}&type=Currency` (unofficial, no auth; `league` must be display name e.g. `Runes of Aldur`).
- **`SpreadsheetModel`:** 20×8 grid — manual numbers, `=A1+B1` formulas (`FormulaEvaluator`: `+ − * /`, parentheses, cell refs), **시세 연동** API cells (base-currency-relative values); recalculates on edit or refresh.
- **`FormulaBuilderDialog`:** **수식 만들기** — in-dialog arithmetic manual, operator buttons, operand fields, live preview; **표에서 고르기** pick mode on the grid (click or drag-select cells; Esc cancels).
- **Persistence:** `QSettings` keys `calculator/sheet_v1`, `calculator/lastLeague`, `calculator/baseCurrencyId`, `calculator/decimalPlaces` (0–8, default 4), `calculator/autoRefreshEnabled`, `calculator/autoRefreshMinutes` (1–120, default 5), `calculator/economyFavorites_v1`, `calculator/geometry` (not in `project.json`).

### 5.9 CPU spike watch (diagnostics)

- **Entry:** bottom **CPU 감시** button (left of **계산기**); opens modeless `SpikeWatchDialog` and starts monitoring immediately; stops when the dialog is closed (no background monitoring when closed).
- **Sampling:** `CpuMonitorWorker` on a dedicated `QThread` uses Win32 `GetSystemTimes` (system CPU %) and `CreateToolhelp32Snapshot` + `GetProcessTimes` (per-process CPU %); no PDH / new vcpkg deps.
- **Spike detection:** `CpuSpikeDetector` — absolute thresholds (system / single process), optional relative jump over rolling median (`deltaMargin`; 0 = off), cooldown debounce.
- **UI:** live Top N process table, **범인 추정** suspect ranking (`CpuCulpritAnalyzer` — weighted spike attribution, elevation during high system load, session baseline), spike event log (clipboard copy includes culprit report), DragAdjust interval/threshold controls; marks events when a PIPBONG feature session is active.
- **Persistence:** `QSettings` keys `spikewatch/*` (geometry, section splitter, interval, thresholds, top N, delta margin).

### 5.10 Profile memo (notepad)

- **Entry:** bottom **메모장** button (left of **CPU 감시**); modeless `MemoDialog`.
- **Content:** plain-text `QTextEdit` per active profile; auto-saves to `profiles/{profileId}/memo.txt` (600 ms debounce, flush on close and profile switch).
- **Profile switch:** `MainWindow::syncMemoDialogProfile` saves the previous profile memo and loads the new profile when the dialog is open or on next open.
- **Persistence:** profile workspace `memo.txt` (travels with `.pipbong` export); window placement in `QSettings` `memo/placement/*`; per-profile open/closed state in `memo/open/{profileId}` (restored on startup and profile switch).

### 5.11 Crash reporting (diagnostics)

- **Install:** `CrashReporter::install()` in `main.cpp` immediately after `QApplication` construction — Win32 unhandled-exception filter, `std::terminate` / purecall / invalid-parameter handlers, and Qt `qInstallMessageHandler` ring buffer (~800 lines). `Win32StackWalker` (DbgHelp `StackWalk64` / `SymFromAddr` / `SymGetLineFromAddr64`) resolves function names when PDBs are present; symbol search path includes the executable directory.
- **GUI hang (Not Responding):** `CrashReporter::installGuiHangWatchdog()` after `install()` — `QTimer` heartbeat on the GUI thread refreshes a cached application-context snapshot; background thread writes a report when heartbeat is silent ~6 s, captures **GUI thread stack** via `SuspendThread` + `GetThreadContext`, **all other process thread stacks** (workflow workers included) in `threads.txt`, hang diagnostics (silent ms, heartbeat age), and launches detached `PIPBONG.exe --crash-report <folder>` (Win32 `MessageBox` fallback if spawn fails). Does not terminate the process.
- **Application context:** `MainWindow` registers `CrashReporter::setContextProvider` — profile, target windows (resolved HWND), selected feature scope, running/abandoned sessions (trigger phase, cooldown, capture lock, block summary, ImageFind poll state), open dialogs, modeless tools, mouse lock, status messages, last button click (`CrashReporter::noteUserAction`) — included in every `report.txt` under `--- application context ---`.
- **On crash:** writes a timestamped folder under `%LOCALAPPDATA%/PIPBONG/PIPBONG/crash/{yyyyMMdd_HHmmss}/` with `report.txt` (`kind: crash|hang|qt_fatal`, build fingerprint incl. **git SHA**, suspected-cause hints, RtlGetVersion OS build, memory/CPU, foreground window, context, WARN/CRIT/FATAL digest, symbolic stacks when available), **`manifest.json`** (structured JSON for AI agents: fingerprint, exception, stack frames, breadcrumbs, workers, `suspectedCauses[]`), `recent_log.txt`, `breadcrumbs.txt`, `app_log.txt`, `worker_status.txt`, `threads.txt` (hang), `kind.txt`, optional `crash.dmp`; crash root **`incidents.json`** index (newest first, capped). Retains the last 10 crash folders.
- **Breadcrumbs:** `CrashReporter::noteBreadcrumb` / `DiagnosticHub` timeline — UI actions, profile switch, run stop, engine abandon, workflow block start/finish, hotkey trigger/hold, overlay pick (`WorkflowEngine`, `HotkeyManager`, `ScreenRegionOverlay`, `MainWindow`).
- **ZIP export:** `CrashReporter::exportReportFolderAsZip` includes `manifest.json` when present.
- **Immediate UI:** Qt fatal messages show modal `CrashReportDialog` on the GUI thread before exit; SEH / CRT / hang handlers spawn a detached `PIPBONG.exe --crash-report <folder>` viewer when in-process UI is unsafe. Startup `showPendingCrashReportIfAny()` remains a fallback when the immediate viewer did not run.
- **Manual:** title bar **도움말 → 오류 보고서** opens the latest saved `report.txt` (or shows a short status when none exist). `CrashReportDialog`: hang vs crash titles, optional user note (`user_note.txt`), **ZIP으로 저장** via `tar.exe`, **복사**, **폴더 열기**. `CrashReporter::exportReportFolderAsZip` packages report artifacts (including `threads.txt` when present).

---

## 6. UX Flows

### Primary workflow

1. Use **창 지정** in **대상 창** to pick the target window.
2. Create a **feature** in the left panel.
3. Add blocks on the right; edit each block (ImageFind supports **화면에서 캡처** / Capture from Screen).
4. Optionally bind a **global hotkey** per feature.
5. **Run** via **실행** menu or feature hotkey — executes selected feature on worker thread.
6. Changes **auto-save**; manual File menu for export/open.

### ImageFind template capture

1. Open ImageFind block editor → **화면에서 캡처**.
2. Win32 overlay over target window; drag-select region; Esc cancels.
3. `CaptureConfirmDialog` shows preview/metadata → save to `templates/`.
4. Template path stored relative to project directory.

### Shutdown

- **종료** button (bottom-right) or window close → `prepareForShutdown`: stop worker, `ScreenRegionOverlay::dismissAll()`, flush auto-save; confirm if workflow running.

### Run controls

- Run/stop: **실행** menu and feature hotkeys (main toolbar run/stop buttons removed).
- Title bar: `PIPBONG {version}` or `PIPBONG {version} - {filename}` when project file open.

### Economy calculator (poe.ninja)

1. Click bottom **계산기** (left of **설정**).
2. Select league → **새로고침** loads PoE2 economy exchange rates.
3. Edit cells: numbers, **수식 만들기** (or type `=A1+B1`), or **시세 연동** on selected cell.
4. Sheet, base currency, favorites, and window layout persist in `QSettings` across restarts.

### CPU spike watch (diagnostics)

1. Click bottom **CPU 감시** (left of **계산기**) — the dialog opens and monitoring starts immediately.
2. Adjust sample interval and CPU thresholds if needed (stop first to edit, then **감시 시작** again).
3. Top N processes refresh on the worker thread; spike events append to the log when thresholds are exceeded.
4. Reproduce mouse stutter or heavy load; inspect which process spiked and whether PIPBONG had an active feature run.
5. **중지** or close the dialog to end sampling.

### Profile memo (notepad)

1. Click bottom **메모장** (left of **CPU 감시**).
2. Type plain-text notes; content auto-saves to the active profile.
3. Switch profiles — open memo loads that profile's saved text (saved separately per profile).

---

## 7. JSON and Project Format

### Root `project.json`

```json
{
  "version": 1,
  "targetWindowTitle": "",
  "projectDirectory": "C:/path/to/project/data",
  "features": [
    /* ... */
  ]
}
```

| Field               | Description                                   |
| ------------------- | --------------------------------------------- |
| `version`           | Project format version (`Project::version()`) |
| `targetWindowTitle` | Target window title for `FindWindow`          |
| `projectDirectory`  | Base path for relative template paths         |
| `features`          | Array of feature objects                      |

### Feature object

```json
{
  "id": "uuid-string",
  "name": "Feature name",
  "enabled": true,
  "runMode": "Toggle",
  "repeatCount": 1,
  "hotkey": { "virtualKey": 112, "ctrl": false, "alt": false, "shift": false },
  "workflow": [
    /* blocks */
  ]
}
```

| Field                                     | Default            | Notes                                                                                                                                                                                                                                           |
| ----------------------------------------- | ------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `runMode`                                 | `"RepeatCount"`    | `Hold`, `RepeatInfinite`, `RepeatCount`, `Trigger` (legacy `"Toggle"` loads as `RepeatCount`)                                                                                                                                                   |
| `repeatCount`                             | `1`                | Used when `runMode` is `RepeatCount`                                                                                                                                                                                                            |
| `triggerCooldownMs`                       | `1000`             | After a **successful** trigger workflow run in `Trigger` mode, wait this many ms before resuming monitor (1 s step in UI, stored as ms; `0` = immediate); not the ImageFind block `pollIntervalMs` retry gap; omitted when default |
| `infiniteExitAfterConsecutiveMisses`      | `0` (omitted)      | When `> 0` with `RepeatInfinite` or `Hold`, stop after this many consecutive loop iterations where template matching fails                                                                                                                      |
| `loopIntervalMs`                          | `0` (omitted)      | Fixed delay between loop iterations for `RepeatInfinite` / `Hold` / `RepeatCount` (5 ms step); omitted when `0` and not using random range                                                                                                      |
| `loopIntervalRandomRange`                 | `false` (omitted)  | When `true` with `RepeatInfinite` / `Hold` / `RepeatCount`, wait a random duration between `loopIntervalMinMs` and `loopIntervalMaxMs` before the next loop                                                                                      |
| `loopIntervalMinMs` / `loopIntervalMaxMs` | `0`                | Random loop-gap bounds (5 ms step); written when `loopIntervalRandomRange` is `true`                                                                                                                                                            |
| `userInputInterrupt`                      | `"Stop"` (omitted) | `"Pause"` — toggle pause/resume on physical keyboard or mouse-button input during run; `"Stop"` — stop the run; `"None"` — ignore user input (no pause/stop). Excludes mouse movement, injected input, and the feature's own hotkey             |
| `pointerVisualFeedback`                   | `true` (omitted)   | When `false`, disables target-window click/match pulse overlay for this feature during runs                                                                                                                                                     |
| `restoreMousePositionOnEnd`               | `false` (omitted)  | When `true`, moves the mouse cursor back to its screen position when the workflow session started                                                                                                                                               |
| `lockMouseToScreenCenterDuringRun`        | `false` (omitted)  | When `true`, clips the physical cursor to the target window center (DWM bounds) for the feature run session; follows window moves (`MouseCenterLock`, mouse block editor)                                                                       |
| `lockMouseToCurrentPositionDuringRun`     | `false` (omitted)  | When `true`, clips the physical cursor to its feature-start screen position for the run session (configured in mouse block editor; mutually exclusive with center lock in UI)                                                                   |
| `lockMouseDuringFirstLoopCount`           | `0` (omitted)      | When `> 0`, clips the cursor to the last template-match screen point for the first N workflow loops; updates on each match success                                                                                    |
| `unlockMouseOnBlockFailureCount`          | `1` (omitted)      | During the early-lock window, cumulative block-finish failures from **any** block that release the early-loop mouse lock early                                                                                                                  |
| `roiCorrection`                           | `false` (omitted)  | When `true` with **무한 반복** or **N회 반복** (≥2), applies ROI correction to **all** ImageFind blocks in the feature. When `false`, enable per block via workflow **ROI 보정** column or ImageFind block editor (`ImageFind` `roiCorrection`) |
| `roiCorrectionExpandPercent`              | `110` (omitted)    | Template-relative corrected search ROI size on loop 2+ when feature `roiCorrection` is on (see ImageFind `roiCorrectionExpandPercent`)                                                                                                          |
| `editFirstTemplateRoiOnStart`             | `false` (omitted)  | When `true`, before the first run of a session, show editable ROI overlay on the first workflow ImageFind block that has templates and custom ROIs; **확인** saves ROI to the block and starts the run; Esc cancels the run                     |
| `hotkeyAllowExtraModifiers`               | `false` (omitted)  | When `true`, feature hotkey fires even if extra Ctrl/Alt/Shift not in the binding are held (e.g. **F4** binding still runs on **Shift+F4**); default is strict exact modifier match                                                             |
| `captureTargetScope`                      | `"Auto"` (omitted) | `"MainOnly"` — feature runs against profile main target window only; `"SubOnly"` — sub target only; `"Auto"` — foreground/visibility heuristic between main and sub (legacy default)                                                                |
| `requireScopedTargetForeground`           | `false` (omitted)  | When `true` with `MainOnly` or `SubOnly`, polls and workflow runs only while that scoped window is the foreground target (not PIPBONG); trigger watch sleeps between polls when inactive (`Feature`, `FeatureEditDialog`, `ExecutionContext`, `ImageFindBlock`, `MainWindow`) |

`hotkey` is optional. `virtualKey` is Win32 VK code.

### Block types (JSON `type` — always English)

#### `ImageFind`

| Field                                 | Default                   | Notes                                                                                                                                                                   |
| ------------------------------------- | ------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `templates`                           | `[]`                      | Relative paths under `templates/`; multiple entries per block                                                                                                           |
| `template`                            | `""`                      | Legacy single path; loaded when `templates` is empty; first `templates` entry is also written for backward compat                                                       |
| `templateMatchMode`                   | `"Any"`                   | `"Any"` (one hit succeeds) or `"All"` (every template must match on the same capture)                                                                                   |
| `templateColorMode`                   | `"Auto"`                  | `"Auto"` (analyze template: grayscale templates reject saturated haystack ROIs; color templates use BGR channel matching and reject effectively grayscale haystack ROIs), `"Grayscale"` (reject saturated color UI regions), or `"Color"` (color templates: BGR matching + reject grayscale haystack ROIs); omitted when `Auto`            |
| `threshold`                           | `0.85`                    | Match confidence threshold                                                                                                                                              |
| `pollIntervalMs`                      | `200`                     | Delay between retries when no match (5–60000 ms, 5 ms step); block polls until success or workflow stop                                                                 |
| `searchArea`                          | `"TargetWindow"`          | `FullScreen`, `TargetWindow`, `CustomRegion`; legacy `"ScreenPercent"` loads as `CustomRegion`                                                                          |
| `customRegion`                        | `{x,y,width,height}`      | Legacy single ROI (screen pixels); migrated to `customRegions` window % on load                                                                                         |
| `customRegions`                       | `[{x,y,width,height}, …]` | **Window-relative percent** (0–100 of target DWM bounds); resolved at capture time so ROI follows window move and resize                                                |
| `customRegionsAnchoredToTargetWindow` | `true` (omitted)          | Always window %; legacy absolute-pixel and virtual-desktop `ScreenPercent` JSON auto-migrates on load                                                                   |
| `percentRegion`                       | `{x,y,width,height}`      | Legacy `ScreenPercent`; migrated to `customRegions` on load                                                                                                             |
| `multiScale`                          | `false`                   | Written as `true` when enabled                                                                                                                                          |
| `minScale` / `maxScale`               | `0.9` / `1.1`             | Written only when non-default                                                                                                                                           |
| `roiCorrection`                       | `false` (omitted)         | Per-block ROI correction when feature `roiCorrection` is off; loop 2+ uses session-only matched template rect from loop 1, stored as window % and re-resolved each poll |
| `roiCorrectionExpandPercent`          | `110` (omitted)           | Loop 2+ corrected search ROI size as % of matched template (100 = same size, 110 = 10% wider/taller per axis); feature JSON uses same field for global correction       |
| `returnToPreviousImageFindOnFailure`  | `false` (omitted)         | On detection failure (miss limit), jump workflow execution to the previous `ImageFind` block in the list                                                                |
| `returnToPreviousMissLimit`           | `1` (omitted)             | Consecutive ImageFind poll misses before return-to-previous triggers; only used when `returnToPreviousImageFindOnFailure` is true                                      |
| `retryAfterNextActionOnFailure`       | `false` (omitted)         | On first detection failure: run the next block once, then retry this block; on second failure jump to the next `ImageFind` block                                        |
| `rememberMultiMatchPositions`         | `false` (omitted)         | Loop 1: remember all threshold hits in the search ROI (top-to-bottom, left-to-right). Loop round `N` replays stored hit `N` without capture/matching (fails when `N` exceeds stored count) |
| `matchPointerFeedback`                | omitted                   | Per-block match/run pointer-feedback animation; same fields as `ClickPointerFeedbackSettings`; omitted when block uses legacy green/red match pulse |

#### `Click`

| Field                     | Default       | Notes                                                                                    |
| ------------------------- | ------------- | ---------------------------------------------------------------------------------------- |
| `target`                  | `"LastMatch"` | `"Fixed"`, `"LastMatch"`, or `"CurrentPosition"`                                         |
| `x`, `y`                  | `0`           | For `Fixed` target; offset from last match center when `lastMatchRelativeOffset` is true |
| `lastMatchRelativeOffset` | `false`       | When true with `LastMatch`, click at match center plus `x`/`y` offset (client coords)    |
| `button`                  | `"Left"`      | `Left`, `Right`, `Middle`, `Back`, `Forward`, `WheelUp`, `WheelDown`                     |
| `action`                  | `"Tap"`       | `Tap`, `Down` (hold), `Up` (release), `MoveOnly` (cursor move only); omitted when `Tap`  |
| `count`                   | `1`           | Click count (`Tap` only)                                                                 |
| `useClientCoordinates`    | `true`        | Client vs screen coords                                                                  |
| `ctrl`, `alt`, `shift`    | `false`       | Keyboard modifiers held during the click                                                 |

#### `KeyPress`

| Field                  | Default          | Notes                                                             |
| ---------------------- | ---------------- | ----------------------------------------------------------------- |
| `virtualKey`           | `0x20` (Space)   | Omitted when `useMainKey` is false                                |
| `useMainKey`           | `true`           | When `false`, only `ctrlAction` / `altAction` / `shiftAction` run |
| `action`               | `"Tap"`          | Main key action; omitted when `useMainKey` is false               |
| `ctrlAction`           | omitted (`None`) | `None`, `Tap`, `Down`, `Up` for Ctrl                              |
| `altAction`            | omitted (`None`) | Same for Alt                                                      |
| `shiftAction`          | omitted (`None`) | Same for Shift                                                    |
| `ctrl`, `alt`, `shift` | legacy           | Legacy `true` loads as `Down`; omitted on save                    |

#### `Wait`

| Field            | Default | Notes                                |
| ---------------- | ------- | ------------------------------------ |
| `ms`             | `500`   | Fixed delay (0–600000 ms, 5 ms step) |
| `randomRange`    | `false` | Use min/max instead                  |
| `minMs`, `maxMs` | `0`     | Random range bounds (5 ms step)      |

#### `Text`

| Field  | Default        | Notes                                                                                                                                                                                 |
| ------ | -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `text` | `""` (omitted) | UTF-8 string typed into the foreground target via `SendInput` (`InputSimulator::sendText`); `\n` / `\r\n` emit Enter, `\t` emits Tab. Legacy JSON `"type": "Comment"` loads as `Text` |

#### Workflow loop regions (feature `workflow` document)

Root feature `workflow` may be a **block array** (legacy) or an **object** when loop regions are used:

```json
"workflow": {
  "blocks": [ /* block objects */ ],
  "loopRegions": [
    {
      "id": "uuid",
      "startBlock": 2,
      "endBlock": 4,
      "exitCondition": "DetectionFailed",
      "detectionMissLimit": 1
    }
  ]
}
```

| Field                     | Default             | Notes                                                                                                                                |
| ------------------------- | ------------------- | ------------------------------------------------------------------------------------------------------------------------------------ |
| `startBlock` / `endBlock` | —                   | **1-based inclusive** block numbers matching the workflow list `#` column; regions must not overlap                                  |
| `exitCondition`           | `"DetectionFailed"` | `DetectionFailed`, `DetectionSucceeded`, `LastMatchSuccess`, `LastMatchFailed`                                                       |
| `detectionMissLimit`      | `1`                 | Consecutive ImageFind poll misses inside the region before detection counts as failed (`DetectionFailed` only); omitted when default |

When `loopRegions` is empty, `workflow` saves as a plain block array for backward compatibility. `WorkflowRunner` repeats each region until its exit condition is met, then continues with the next block after `endBlock`.

**Stability rule:** Never localize JSON `type` values or enum strings used in serialization.

---

## 8. Critical Implementation Patterns

### 8.1 Win32 screen-region overlay (mandatory — do not regress)

**Status:** Verified working on Windows (2026-06). **Do not** replace with a Qt `QWidget` overlay without explicit user approval and full regression testing.

**Purpose:** Drag-select a template region over the POE game window from **화면에서 캡처** in `ImageFindEditor`.

#### Why not Qt `QWidget`?

Mixing Qt logical geometry, `WA_TranslucentBackground`, and `SetWindowPos` in physical pixels caused wrong overlay placement, click-through to the game (Windows error beep), and unreliable Esc handling.

#### Architecture

| Layer                                        | Responsibility                                                          |
| -------------------------------------------- | ----------------------------------------------------------------------- |
| `ScreenRegionOverlay`                        | Static API only — **not** a `QWidget` subclass                          |
| Win32 popup `HWND`                           | Topmost layered window over POE bounds; owns input during pick          |
| `ScreenCapture::getTargetWindowScreenRect()` | POE bounds via DWM `DWMWA_EXTENDED_FRAME_BOUNDS` (physical pixels)      |
| `ImageFindEditor` callback                   | BitBlt via `ScreenCapture::capturePhysicalRect` **before** host restore |
| `MainWindow::prepareForShutdown`             | Calls `ScreenRegionOverlay::dismissAll()`                               |

#### Win32 overlay rules

1. **Create** with `CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED, …, WS_POPUP, x, y, w, h, …)` using **physical** bounds from `getTargetWindowScreenRect()`.
2. **Do not** mix Qt `setGeometry()` / `SetWindowPos()` on a Qt widget for overlay placement.
3. **Hit testing:** `SetLayeredWindowAttributes(hwnd, 0, alpha, LWA_ALPHA)` on `WM_CREATE`. **Never** `WS_EX_TRANSPARENT`.
4. **Input:** `WM_LBUTTONDOWN` / `WM_MOUSEMOVE` / `WM_LBUTTONUP` with `SetCapture` / `ReleaseCapture`. Selection in **physical** screen coordinates (`ClientToScreen`).
5. **Esc cancel:** `RegisterHotKey(hwnd, id, 0, VK_ESCAPE)` + `WM_KEYDOWN`.
6. **Paint:** GDI in `WM_PAINT` (dim fill + selection rect). Hint text from `tr()` as `std::wstring` at pick start.
7. **Teardown:** `UnregisterHotKey`, `DestroyWindow`, invoke pick callback **immediately** (BitBlt capture must see the game, not the overlay), then defer host restore via `QTimer::singleShot(0, qApp, …)`.

#### Host dialog during pick (`BlockEditorDialog`)

- Opened with `exec()`. **`hide()` or `setVisible(false)` terminates `exec()` with `Rejected`** — do not use.
- Use **`parkHostOffScreen()`** / **`restoreHost()`** instead.
- Run pick **callback before `restoreHost()`** so BitBlt captures the game, not the editor.

#### DPI

- `Application::ensureDpiAwareness()` in `main()` **before** `QApplication` (`PER_MONITOR_AWARE_V2`).
- Overlay placement stays in Win32 physical pixels.

#### Entry points

- `ScreenRegionOverlay::startPick(hostWidget, callback)` — from `ImageFindEditor`
- `ScreenRegionOverlay::dismissAll()` — shutdown, cancel, or before new pick

#### Anti-patterns (known failures)

- Qt frameless translucent `QWidget` + `WA_TranslucentBackground` for game overlay
- `grabMouse()` / `grabKeyboard()` on Qt widget instead of native mouse messages
- `WM_NCHITTEST` / `HTCLIENT` hacks on Qt layered widgets without coordinate sync
- Restoring host window before BitBlt in pick callback
- Replacing `parkHostOffScreen` with `hide()`

#### Known limitation

If POE runs **as administrator**, a non-elevated PIPBONG process may not receive input over the game window. Fix: run PIPBONG with matching elevation.

#### Key files

- `src/ui/editors/ScreenRegionOverlay.h` / `.cpp`
- `src/ui/editors/ImageFindEditor.cpp`
- `src/core/capture/ScreenCapture.cpp`
- `src/main.cpp`
- `src/app/MainWindow.cpp`

### 8.2 Workflow block list drag-and-drop

- Defer `blockRowsReordered` until after `QTableWidget::startDrag` returns.
- Disable `Qt::ItemIsDropEnabled` on row items so drops target between rows.
- Disable reorder while workflow is running.

### 8.2.1 Reorderable sidebar lists (feature / library / profile)

**Status:** Verified working on Windows (2026-07). Sidebar `QListWidget` reorder and cross-panel drops share `ReorderableListWidget` — do not reimplement per-list drag logic.

| Layer                   | Responsibility                                                                                                                                                                   |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `ReorderableListWidget` | Insertion-line indicator, `startDrag` / `dropEvent`, `rowsReordered` + `multiRowsReordered` + `externalItemDropped` signals; multi-select drag reorders as a block               |
| `ListDragAutoScroll`    | Shared edge auto-scroll + mouse-wheel scroll during drag (`begin`/`end` around `drag->exec`, external drop-target sessions); used by `ReorderableListWidget`, `BlockListWidget`, calculator |
| Subclass hooks          | `buildDragMimeData`, `acceptsExternalMime`, `canStartDragFromRow`, `minimumDropInsertionIndex`                                                                                   |
| Persistence             | Parent connects reorder signals → model save → `refresh()` (feature `Project::moveFeature` / `moveFeatures`, library `manifest.json`, profile `ProfileManager::reorderProfiles`) |
| Cross-panel MIME        | `FeatureDragMime` supports multi-id payloads (`ids` array); drops copy all selected items                                                                                        |

Subclasses: `FeatureListWidget`, `FeatureLibraryListWidget`, `ProfileListWidget` (default profile row 0: no drag, min insertion index 1). Cross-panel MIME: `FeatureDragMime`. Disable via `setReorderEnabled(false)` / `setTransferEnabled(false)` while workflows run.

**Drag visuals:** `ListDragVisuals` — lifted pixmap on `QDrag`, dashed source slot, snap-in settle on internal reorder and library import drop. Workflow `BlockListWidget` uses the same helpers.

Key files: `src/ui/widgets/ReorderableListWidget.*`, `src/ui/widgets/ListDragVisuals.*`, `src/ui/widgets/ListDragAutoScroll.*`, `src/ui/FeatureDragMime.*`.

### 8.3 Code conventions

- Match surrounding C++/Qt style; minimal diffs.
- UI strings: Korean via `tr()` / `QStringLiteral`.
- Block log messages: Korean.
- No hardcoded version strings — use `PIPBONG_VERSION` / `QCoreApplication::applicationVersion()`.

### 8.4 Qt stylesheet and changeEvent (mandatory — no startup crash)

**Never** call `setStyleSheet()` from `changeEvent` on `QEvent::StyleChange`. Qt re-posts `StyleChange` after every `setStyleSheet`, causing infinite recursion and stack overflow (`0xC00000FD`) — the app exits after a few seconds with no visible window.

| Rule           | Detail                                                                                                               |
| -------------- | -------------------------------------------------------------------------------------------------------------------- |
| Stylesheet     | Apply **once** in constructor / `setupUi`; use `palette(...)` in QSS for theme-aware colors                          |
| Program hover  | `Application` applies `UiHoverFeedback::programWideStyleSheet()` once at startup; custom list rows use `State_MouseOver` in delegates — never re-apply from `StyleChange` |
| `changeEvent`  | React only to `PaletteChange` / `ApplicationPaletteChange` when updating colors                                      |
| Dynamic colors | Use `QPalette` on labels (`setPalette`, `setStyleSheet` on children avoided) with `m_updatingTheme` reentrancy guard |
| Never          | `StyleChange` → `setStyleSheet` / unguarded `setPalette` cascade                                                     |

Reference implementations: `TargetWindowDetailPanel`, `CustomTitleBar`. Cursor rule: `.cursor/rules/qt-changeevent-stylesheet.mdc`.

### 8.5 Template capture and post-pick UX (mandatory — manual verify)

After overlay pick or template capture changes, **manually test on Windows** before marking the task done:

| Check                   | Expected                                                                                            |
| ----------------------- | --------------------------------------------------------------------------------------------------- |
| Confirm dialog position | Near release cursor, clamped on-screen (`positionDialogNearGlobalPoint`, `deferUntilHostRestored`)  |
| Cursor visibility       | Pointer visible over confirm dialog, main window, and block editor after pick                       |
| PNG content             | No overlay dim, no selection chrome, no cursor in saved template                                    |
| Teardown order          | Overlay destroyed → sync BitBlt (`capturePhysicalRectForTemplate`) → restore parked host → modal UI |

**Never** use `ShowCursor(FALSE)` loops in `capturePhysicalRectForTemplate` — corrupts global display count and hides the cursor over the app.

Post-pick modals: `ScreenRegionOverlay::deferUntilHostRestored` (not a bare `QTimer::singleShot` that races host restore).

Cursor rule: `.cursor/rules/ux-regression-checklist.mdc`.

### 8.6 Physical keyboard state during workflow runs (mandatory — do not regress)

**Status:** Verified working on Windows (2026-06). Ending a workflow loop must **not** release Shift/Ctrl/Alt the user was already holding **before the feature session started**. Keys PIPBONG pressed during the run (KeyPress **누름**, modifier **누름**, Click block modifiers left down) are **released automatically** when each loop iteration or the feature session ends.

#### Symptom (user-held modifiers — do not regress)

User holds **Shift** (run/walk in games) while a feature runs — often **click-only** blocks, **Hold** run mode, mouse side-button hotkey (**앞으로 가기** / XButton2), or infinite repeat. When the loop stops, the game behaves as if Shift was released even though the finger is still on the key. Workflow blocks may not include any KeyPress or modifier Click blocks.

#### Run-end keyboard restore (default)

| Rule                       | Detail                                                                                                                                           |
| -------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------ |
| Track                      | `InputSimulator` records synthetic KEYDOWN/KEYUP into `ExecutionContext::m_pipbongHeldVirtualKeys` while the worker runs                         |
| Restore                    | `ExecutionContext::restoreRunKeyboard()` after each `WorkflowRunner::run` and `endRunKeyboardSession()` in `finishRunSession`                    |
| Scope                      | Only virtual keys PIPBONG actually sent DOWN and did not later UP — not keys the user held before the session (those never get a synthetic DOWN) |
| Per-block guards unchanged | `GetAsyncKeyState` + pre-block `ModifierSnapshot` still prevent duplicate DOWN/UP during blocks                                                  |

#### Root causes (historical bugs — user-held modifiers)

| Cause                                           | Why it breaks physical holds                                                    |
| ----------------------------------------------- | ------------------------------------------------------------------------------- |
| `AttachThreadInput` in focus restore            | Detach clears modifier state Windows tracks for keys still held physically      |
| Unconditional `SendInput` KEYUP                 | Synthetic KEYUP cancels a real hold, not only PIPBONG's own synthetic DOWN      |
| `reassertPhysicallyHeldModifiers` on run finish | End-of-loop KEYDOWN/KEYUP “sync” disturbed real keyboard state — **removed**    |
| Hold hotkey UP delivered to game                | Feature binding release (e.g. side button UP) reaches target app when loop ends |
| Global `SendInput` for client clicks            | Keyboard/mouse input queue pollution vs. in-window `SendMessage`                |

#### Architecture (required)

| Layer                     | Responsibility                                                                                                                                                                                          |
| ------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `restoreForegroundWindow` | `AllowSetForegroundWindow(ASFW_ANY)` + `SetForegroundWindow` only — **never** `AttachThreadInput` (`HotkeyManager.cpp`, `ScreenCapture.cpp`)                                                            |
| `InputSimulator`          | Modifier KEYDOWN/KEYUP guarded by `GetAsyncKeyState` (generic + L/R VK); track `AppliedKeyModifiers` per block; track session `m_pipbongHeldVirtualKeys` for run-end restore                            |
| `HotkeyManager`           | Low-level keyboard/mouse hooks swallow consumed feature hotkeys (`return 1`); ignore `LLKHF_INJECTED` / `LLMHF_INJECTED`                                                                                |
| Run teardown              | `WorkflowEngine` worker calls `restoreRunKeyboard()` after each loop; `finishRunSession` calls `endRunKeyboardSession()` — releases **PIPBONG-held keys only**, never blind sync of full keyboard state |

#### InputSimulator rules

1. **`pressModifiersIfNeeded`**: Send KEYDOWN for Ctrl/Alt/Shift only when the Click/KeyPress block requests it **and** `GetAsyncKeyState` reports the modifier is **not** already down (check `VK_SHIFT` / `VK_LSHIFT` / `VK_RSHIFT`, same pattern for Ctrl and Alt).
2. **`releaseAppliedModifiers`**: After Tap actions, send KEYUP only for modifiers in `AppliedKeyModifiers` that were **not** already down in a pre-block `ModifierSnapshot` — never KEYUP keys the user held before the block started.
3. **`sendKey` (KeyPress block)**: For modifier virtual keys, skip Tap entirely when `isModifierVirtualKeyPhysicallyDown`.
4. **`clickAtClient`**: Convert client coords to screen, then `SetCursorPos` plus `SendInput` button down/up (no `SendMessage` clicks — games swallow those). Skip modifier snapshot when the block requests no Ctrl/Alt/Shift (`InputSimulator::clickAt`).
5. **Screen-coordinate fallback** (`clickAt` without valid client path): still uses `SendInput` for mouse; modifier press/release follows the same `AppliedKeyModifiers` guards.

#### HotkeyManager rules

1. **`holdKeyboardHookProc` / `mouseHookProc`**: When `handleHoldKeyEvent` / `handleMouseButtonEvent` returns true, return **`1`** so the event is **not** forwarded to other apps (`CallNextHookEx` must not run for swallowed events).
2. **Injected input**: Ignore events with `LLKHF_INJECTED` (keyboard) or `LLMHF_INJECTED` (mouse) so PIPBONG's own `SendInput` does not re-enter hotkey handling.
3. **Hold mode bindings**: Swallow every matching physical DOWN (including Windows auto-repeat while held) and the paired UP for the bound key or mouse button so the target app never sees the feature hotkey as input; workflow `SendInput` taps still use `LLKHF_INJECTED` and reach the game. When `FeatureHotkeyGate` is active (explicit scope **or** any visible app `QDialog`), do **not** swallow — hotkey execution is already blocked and UI key capture must receive the event.
4. **Foreground**: Before emitting hold/trigger signals, restore previous foreground with the same `restoreForegroundWindow` helper (no `AttachThreadInput`).
5. **Modifier match**: Default strict — `HotkeyBinding::modifiersMatch(false)` requires Ctrl/Alt/Shift to match the binding exactly (e.g. plain **F4** does not fire on **Alt+F4**). Per-feature `hotkeyAllowExtraModifiers` opts in to loose match: required modifiers must be down; extra held modifiers are ignored (`Feature`, `FeatureEditDialog`, `HotkeyManager`).

#### Explicit removals (do not reintroduce)

- `reassertPhysicallyHeldModifiers` (was in `InputSimulator`, `HotkeyManager`, `MainWindow::finishRunSession`, `WorkflowEngine` — deleted)
- `AttachThreadInput` / `DetachThreadInput` in any focus-restore path
- Blind run-end keyboard sync (KEYUP every modifier regardless of who pressed it)

#### Manual verification (required for input / hotkey / workflow changes)

| Step                                                                                                  | Expected                                  |
| ----------------------------------------------------------------------------------------------------- | ----------------------------------------- |
| Hold **Shift** in target app; run click-only feature on **Hold** + side-button hotkey; release hotkey | Shift remains held in-game                |
| Stop infinite / N-repeat mid-loop while Shift held                                                    | Same — no modifier drop                   |
| Click block with **Shift** checked while user already holds Shift                                     | No spurious release when loop ends        |
| KeyPress **누름** (or modifier **누름**) during run; stop feature                                     | SBM-pressed key is released in target app |

#### Key files

- `src/core/input/InputSimulator.cpp` — modifier guards, session key tracking, `restoreTrackedKeyboard`
- `src/core/workflow/ExecutionContext.cpp` — `restoreRunKeyboard`, `endRunKeyboardSession`
- `src/core/workflow/WorkflowEngine.cpp` — restore after each loop iteration
- `src/app/HotkeyManager.cpp` — hooks, swallow, `restoreForegroundWindow`
- `src/core/capture/ScreenCapture.cpp` — shared `restoreForegroundWindow`
- `src/app/MainWindow.cpp` — `finishRunSession` → `endRunKeyboardSession`

Cursor rule: `.cursor/rules/physical-keyboard-preservation.mdc`.

### 8.7 Drag-adjust numeric input (mandatory default)

**Status:** Program-wide policy (2026-06). Numeric fields in block editors and feature dialogs use **`DragAdjustSpinBox`** (integer) or **`DragAdjustDoubleSpinBox`** (decimal) — not stock `QSpinBox` / `QDoubleSpinBox` with up/down arrows.

| Rule           | Detail                                                                                                            |
| -------------- | ----------------------------------------------------------------------------------------------------------------- |
| Widgets        | `src/ui/widgets/DragAdjustSpinBox.*`, `DragAdjustDoubleSpinBox.*`                                                 |
| Interaction    | Single click → text input; horizontal drag anywhere on field; `NoButtons`; `SizeHorCursor` (I-beam while editing) |
| Step           | Every 4 horizontal px: `singleStep()` (int and double); Shift ×10; Ctrl ×100                                      |
| Drag threshold | `QApplication::startDragDistance()` before drag steals the click                                                  |
| Labels         | Put unit suffixes (`ms`, `회`) on adjacent labels when possible (`WaitEditor::makeMsInputRow`)                    |
| Never          | Add raw spin boxes in UI unless user explicitly requests stock arrows                                             |

Cursor rule: `.cursor/rules/drag-adjust-numeric-input.mdc`.

### 8.8 IDE / Cursor build workflow (mandatory — do not regress)

**Status:** Verified working on Windows (2026-06). Strengthened 2026-07. F5 path locked 2026-07-10 (v0.8.82). IDE build and F5 **must not** trigger CMake Tools configure, vcpkg reinstall, or CodeLLDB attach. Use tracked `.vscode/` + `scripts/build-release.ps1` / `build-and-run.ps1` only.

| Layer       | Rule                                                                                         |
| ----------- | -------------------------------------------------------------------------------------------- |
| Build       | **Ctrl+Shift+B** / `빌드.bat` / `.\scripts\build-release.ps1` only                           |
| Run (F5)    | Unconditional `workbench.action.tasks.test` → **Build and Run** → `Start-Process`            |
| F5 success  | Terminal prints **`Started PIPBONG.exe`** (not blank / not `codelldb-launch`)                |
| Debug       | Not on F5 — `launch.json` **`configurations: []`**; never restore CodeLLDB as daily F5       |
| Keybindings | `scripts/fix-pipbong-cursor-f5.ps1`; **never** gate primary F5 on `workspaceFolder =~`     |
| CMake Tools | Fully off in `.vscode/settings.json` — see §3.1                                              |
| Recovery    | `.\scripts\recover-ide-build.ps1` + Reload Window                                            |
| Git         | Tracked `.vscode/*` whitelisted in `.gitignore` — never delete from repo                     |
| Exclude     | `build-clangd/` — do not use as CMake build dir                                              |
| AI          | **Never** `cmake --preset` when `build/CMakeCache.txt` exists — see §3.2, `no-full-rebuild.mdc` |

**Recovery:** [§3.1](#31-ide--cursor-build-workflow-mandatory--do-not-regress), [§3.2](#32-no-full-rebuild--vcpkg-lock-prevention-mandatory), `.cursor/rules/f5-build-and-run.mdc`, `.cursor/rules/ide-build-workflow.mdc`, `.cursor/rules/no-full-rebuild.mdc`.

### 8.9 Column divider and resize grab zones (mandatory default)

**Status:** Program-wide policy (2026-07). All custom column-divider hit tests, horizontal threshold-drag slack, splitter bars, frameless window resize borders, and list/table **row-height** header-bottom drags use shared constants in `src/ui/UiResizeHandle.h` — do not hardcode narrow 4–5 px zones.

| Surface                                                               | Constant / rule                                                                                                      |
| --------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------- |
| Column divider cursor + drag                                          | `UiResizeHandle::kDividerHalfWidthPx` (±10 px) — `ListColumnHeaderWidget` on feature list and workflow block list (`FeatureListPanel`, `BlockListWidget`) |
| In-cell horizontal drag slack                                         | Same `kDividerHalfWidthPx` — e.g. ImageFind **기준/감지** threshold drag (`BlockListWidget::imageFindScoreColumnAt`) |
| Row-height divider (list header bottom)                               | `kDividerHalfHeightPx` (bottom 10 px); drag delta via `scaleListRowHeightDragDelta` (`kListRowHeightDragPixelsPerStep` = 8); clamp via `clampListRowHeight` — feature list + workflow block list (`ListColumnHeaderWidget`) |
| `QSplitter` handles                                                   | Always call `UiResizeHandle::configureSplitter` (18 px handle + non-collapsible panes) — also via `UiStateManager::registerSplitter` |
| Frameless main window edges                                           | `kWindowResizeBorderPx` (10 px) — `MainWindow::nativeEvent`                                                          |

**When adding a multi-pane layout:** use `QSplitter` + `configureSplitter`; persist `saveState`/`restoreState` for dialog-owned splitters (main window uses `UiStateManager`). Do not ship side-by-side or stacked resizable panes with only stretch factors and no splitter.

**List column header resize (feature list + workflow block list):** see [§8.11](#811-list-column-header-resize-mandatory--do-not-regress) and `.cursor/rules/list-column-header-resize.mdc`. **Verified reference:** git tag **`v0.8.141`**.

### 8.10 ClipCursor and foreign game mouse confinement (mandatory — do not regress)

**Status:** Fixed 2026-07-10 (v0.8.86). Games that confine the cursor with Win32 `ClipCursor` (e.g. MOBAs) lose confinement when PIPBONG calls `ClipCursor(nullptr)` without having applied its own lock.

| Rule | Detail |
| ---- | ------ |
| Scope | `ClipCursor` is **system-wide** — not per-process |
| `MouseCenterLock` | On first engage: `GetClipCursor` → save rect; apply PIPBONG clip. On last release: restore saved rect (or `nullptr` only if we applied and had no saved rect) |
| No-op release | `releaseAll()` when PIPBONG never engaged a lock must **not** call `ClipCursor` |
| Reconcile | `reconcileMouseLocksFromRunningSessions()` calls `releaseAll()` only when `MouseCenterLock::isActive()` |

Key files: `src/app/MouseCenterLock.cpp`, `MainWindow::reconcileMouseLocksFromRunningSessions`.

### 8.11 List column header resize (mandatory — do not regress)

**Status:** Verified working on Windows (2026-07-15, v0.8.138–0.8.141). If this regresses, restore behavior from git tag **`v0.8.141`** before redesigning.

#### Why not stock `QHeaderView`?

Qt `Interactive` / `Stretch` / filler columns caused dead handles, inverted resize, clipped **매칭**, and header text disappearing (v0.8.119–0.8.131). Both lists use a **custom header widget** above the table.

#### Architecture

| Layer | Responsibility |
| ----- | -------------- |
| `ListColumnHeaderWidget` | Shared chrome: paint header background, column labels, vertical `|` guides (`paintDividerGuides`); mouse tracking; divider drag with dashed guide line; optional row-height handle on header bottom edge (feature list) |
| `BlockListWidget::wireListColumnHeader` | Workflow providers: edges from **`columnViewportPosition` + `columnWidth`** (`blockListColumnEdgesFromTable`); `blockListDividerHandleAt` / `blockListDividerXs`; `applyPairwiseColumnResize` on drag |
| `FeatureListPanel::wireListColumnHeader` | Feature providers: `featureListColumnEdges` from `FeatureListColumnLayout`; per-boundary width rules in `applyDrag` switch |
| `BlockListColumnLayout` / `FeatureListColumnLayout` | Persisted widths + row height; workflow stores explicit `summaryWidth`; `reconcileSummarySlack()` on panel resize |
| Stock `QHeaderView` | Workflow: **hidden** (`hide()`, height 0) after `initBlockListColumnHeader` — custom header is the only resize UI |

#### Divider hit-test rules

1. Horizontal grab: `UiResizeHandle::isWithinHorizontalGrab` → ±`kDividerHalfWidthPx` (10 px).
2. Workflow divider X positions: **left edge** of each visible column from the **live table**, not from stale layout math.
3. **Must include `summaryDividerX`** at column `kColSummary` (동작|요약 boundary). Omitting it was v0.8.137.
4. `ListColumnHeaderWidget`: `Qt::WA_Hover`, `enterEvent`/`leaveEvent` refresh `SplitH` cursor (v0.8.135).
5. On drag start: snapshot layout (`dividerDragStarted` → `m_headerDragStartLayout`); apply delta to snapshot, not cumulative layout drift.

#### Pairwise column resize (workflow)

`applyPairwiseColumnResize(rightColumnIndex, deltaX, startLayout)` adjusts **left and right** neighbor widths with per-column min/max clamps. **요약** width is stored; metric columns have fixed mins; slack goes to **요약** via `reconcileSummarySlack()` when the table viewport grows/shrinks.

#### Workflow panel vertical split (block list vs **블록 추가**)

| Item | Rule |
| ---- | ---- |
| Widget | Stock `QSplitter` on `WorkflowEditorPanel::m_workflowSplitter` |
| Minimum heights | Block list pane ≥ 120 px; **블록 추가** pane ≥ 88 px (`setMinimumHeight` on splitter children) |
| Clamp | `clampWorkflowSplitterSizes()` after drag (`splitterMoved`), panel `resizeEvent`, and `MainWindow` post-`restoreAll` — prevents collapsing either pane |
| Persistence | `UiStateManager::registerSplitter(..., "workflowEditor/vertical_v2")` — new key ignores corrupt saved states from `workflowEditor/vertical` |
| No feature selected | Do **not** call `setEnabled(false)` on the panel — only disable add/edit via `setEditingEnabled` && `m_feature` |

**Do not** reintroduce `DampedSplitter` or incremental `moveSplitter` scaling on the handle — it fought Qt's built-in drag and could zero out the block list.

#### Anti-patterns

- Reintroducing `BlockListColumnHeader`, viewport `eventFilter` resize, `QHeaderView::Stretch` mid-table, or hidden stretch filler columns.
- Disabling the whole `WorkflowEditorPanel` when `refresh()` has no feature.
- Computing workflow divider X from layout-only rects while the table has different widths.

#### Manual regression (required before closing header/resize tasks)

1. Workflow: every `|` shows `↔` on hover; drag resizes the expected column pair; **동작|요약** works; **매칭** pinned right.
2. Feature: **사용|▶|기능|방식|키** dividers + header-bottom row height.
3. Dark theme: divider guides readable.
4. Empty feature selection: vertical splitter still draggable.

#### Key files

- `src/ui/widgets/ListColumnHeaderWidget.h` / `.cpp`
- `src/ui/BlockListWidget.cpp` — `blockListColumnEdgesFromTable`, `wireListColumnHeader`, `applyPairwiseColumnResize`, `reconcileSummarySlack`
- `src/ui/FeatureListPanel.cpp` — `wireListColumnHeader`
- `src/ui/WorkflowEditorPanel.cpp` — splitter + `refresh()` enable policy
- `src/ui/UiResizeHandle.h`

Cursor rule: `.cursor/rules/list-column-header-resize.mdc`.

### 8.12 Session run policy sim (dev regression — automatic on every PIPBONG link)

**Status:** Added 2026-07 (v0.8.220–0.8.222). Headless checks for trigger/hold/repeat session **policy** — not UI, capture, or input.

| Layer | Role |
| ----- | ---- |
| `SessionRunPolicy` | Production policy (`MainWindow` delegates here) |
| `SessionRunPolicyInvariants` | Invariant checks + exhaustive grid + fuzz |
| `PIPBONGPolicySim` | Dev-only exe (~tens of KB); manual scenarios + ~990 grid states + 4096 fuzz samples |
| **CMake `POST_BUILD` on `PIPBONG`** | After every successful **PIPBONG** link, runs `run-policy-sim-postbuild.ps1` → sim + `build/policy-sim-report.txt` |
| `scripts/run-policy-sim.ps1` | Manual: build `PIPBONGPolicySim` only + run (no full app relink) |
| `PIPBONG_RUN_POLICY_SIM_ON_BUILD` | CMake option (default **ON**); set **OFF** to disable POST_BUILD hook |
| `PIPBONG_SKIP_POLICY_SIM=1` | Runtime skip for one build (POST_BUILD script honors env var) |

**Automatic paths (no extra command):** `build-release.ps1`, `빌드.bat`, Ctrl+Shift+B, F5 (`build-and-run.ps1` → `build-release.ps1` → `cmake --build … PIPBONG` → POST_BUILD sim), `package-release.ps1` / GitHub release.

**When to run `run-policy-sim.ps1` alone:** policy-only edits without relinking PIPBONG, or quick re-check after changing sim scenarios.

**Stage 2 workflow dry-run (manual):** `scripts/run-workflow-dry-run.ps1` builds and runs `PIPBONGWorkflowDryRunSim` — today: wait-only `WorkflowRunner` smoke (R6.2); mock capture/match scenarios planned.

**Stage 2 (in progress):** `PIPBONGWorkflowDryRunSim` links `WorkflowRunner` + Wait + loop-region + ImageFind match/return scenarios (v0.8.379); injected haystack via `ScreenCapture` dry-run API; POST_BUILD via `run-workflow-dry-run-postbuild.ps1` (`PIPBONG_SKIP_WORKFLOW_DRY_RUN=1` to skip). Manual: `scripts/run-workflow-dry-run.ps1` or `cmake --build build --config Release --target PIPBONGWorkflowDryRunSim`. Trigger/retry scenarios — [§8.21 R6.2](#phase-r6--automated-workflow-dry-run-stage-2).

### 8.14 App stutter profiling (mandatory — PIPBONG lag / UI stall diagnosis)

**Status:** Added 2026-07 (v0.8.328). **Single unified profiler** — replaces `AppSpikeProfiler`, `ProfileSwitchProfiler`, `FeatureToggleProfiler`, `MultiHoldProfiler`, `WorkflowRunProfiler`, `CursorStutterProfiler`, and related output folders/scripts.

| Layer | Role |
| ----- | ---- |
| `AppStutterProfiler` | Opt-in 50 ms GUI pulse timer (stall thresholds 80/150/300/1000 ms) + 500 ms background CPU sampler |
| CPU | Reuses `SystemCpuSampler`, `ProcessCpuSampler`, `CpuSpikeDetector` (same family as **CPU 감시**) |
| Session context | `MainWindow::applyRunUiState` → `setActiveFeatureSessionCount` / `setPipbongFeatureBurstActive` |
| Enable | `program/appStutterProfiling` (**default OFF**) or env `PIPBONG_APP_STUTTER_PROFILE=1`; legacy `program/appSpikeProfiling` / `program/cursorStutterProfiling` read once if new key missing |
| Output | **Repo** `app-stutter/latest.md` + **`%LOCALAPPDATA%/PIPBONG/PIPBONG/app-stutter/latest.md`** fallback |
| Flush | App shutdown (`prepareForShutdown`), crash/hang (`CrashReporter`), critical GUI stall (≥1000 ms) |
| Operations | `AppStutterOperationScope` on profile switch, trigger, run, hotkey sync, workflow refresh/engine |
| Report | `format_version: 2` — operation summary + breadcrumbs section |

**User → AI workflow:** Enable **앱 스터터 진단** only while reproducing → run PIPBONG → reproduce lag/stutter → exit → read **`app-stutter/latest.md`** — **Auto diagnosis** first (do **not** ask user for workflow blocks).

**Do not** leave profiling ON during daily play — 50 ms GUI timer + CPU thread add overhead.

**Do not** add subsystem-specific profiler classes — extend `AppStutterProfiler` event kinds or `DiagnosticHub` breadcrumbs instead.

Cursor rule: `.cursor/rules/app-stutter-profiling.mdc`.

### 8.18 Live session log (mandatory — 응답없음 / force-kill diagnosis)

**Status:** Added 2026-07-28 (v0.8.346). **Always-on** append-only log — does not depend on crash/hang UI or detached `--crash-report` viewer.

| Layer | Role |
| ----- | ---- |
| `LiveSessionLog` | Session `latest.log` — Qt log lines (via `CrashReporter` recent log), `DiagnosticHub` app log + breadcrumbs, hang snapshot block |
| Output | **Repo** `live-session/latest.log` (when dev tree writable) + **`%LOCALAPPDATA%/PIPBONG/PIPBONG/live-session/latest.log`** (primary) |
| Flush | ~400 ms batch; immediate on hang marker; `aboutToQuit` session end line |
| Hang | `CrashReporter::reportGuiThreadHang` calls `flushHangSnapshot` **before** heavy crash folder work |
| Install | `CrashReporter::install()` → `LiveSessionLog::install()` (new file each process start) |

**User → AI workflow:** User reports **응답없음** / force-kill / no error dialog → read **`live-session/latest.log`** (repo mirror or AppData path in file header) — **auto diagnosis from log tail first** (do **not** require `crash/` folder). Optional: `scripts/analyze-live-session.ps1`.

**Complements** §8.14 `AppStutterProfiler` (opt-in stalls) and §5.11 crash/hang artifacts — use live log when those paths fail.

Cursor rule: `.cursor/rules/live-session-log.mdc`.

### 8.17 Profile auto-switch (mandatory — do not regress)

**Status:** Rewritten 2026-07-27 (v0.8.330). Single **`ForegroundWindowMonitor`** input path — no 100 ms poll, no scattered `GetForegroundWindow` in `MainWindow.cpp`.

| Layer | Rule |
| ----- | ---- |
| **Detect** | **`ForegroundWindowMonitor`** only — WinEvent `EVENT_SYSTEM_FOREGROUND` → GUI-thread `foregroundChanged` / `altModifierReleased`; `start()` before profile load captures initial `GetForegroundWindow()` once |
| **Entry** | **`MainWindow::onForegroundStateChanged`** → **`applyProfileSwitchFromForegroundState(state)`** — never re-query Win32 foreground inside coordinator |
| **Resolve** | `ProfileForegroundResolver::resolve` — **1)** foreground exe path vs profile main/sub `linkedTargetProcessPath` (longest title binding wins on tie); **2)** title substring only when exe path empty, or stored exe matches foreground, or no other profile owns that exe; **3)** default profile |
| **Switch** | When resolved profile ≠ active → **`executeProfileSwitch`** immediately (80 ms min-interval ping-pong guard only) |
| **Defer** | Alt held (linked targets only), list drag active, or switch pipeline in progress → `m_deferredProfileSwitchId` + `flushDeferredProfileSwitchIfIdle` |
| **Skip** | PIPBONG foreground, shell transient HWNDs, profile switch pipeline active; block-editor open defers **switch** only (monitor keeps updating) |
| **Pipeline** | `executeProfileSwitch`: sync stop/save/`setActiveProfile` → `singleShot(0)` `loadActiveProfile` → `onForegroundStateChanged(currentState())` → `restorePersistedTriggerSessions` + `finishForegroundSessionGate` |

**Manual verify:** App start reflects current focus; game↔browser profile switch is immediate; Alt+Tab picker does not flip profiles mid-picker; Alt release commits deferred switch; PIPBONG focus does not spuriously switch to default; unrelated window → default profile; empty-title game (LOL) matches by process path.

Key files: `ForegroundWindowMonitor.*`, `ForegroundWindowState.*`, `ProfileForegroundResolver.*`, `ProfileSwitchCoordinator.*`, `ForegroundRunGate.*`, `TargetWindowController.*`, `RunSessionController.*`, `MainWindow.cpp` (shell wiring, `executeProfileSwitch`, session map).

#### MainWindow refactor manual regression (agents — run after each refactor phase)

**Status:** Added 2026-07-27 (MainWindow split). **Not** user-facing. Run on Windows before closing any phase that touches foreground/profile/run gates.

| # | Scenario | Expected |
| --- | --- | --- |
| 1 | App start with linked game/browser already foreground | Active profile matches focus; hotkeys work without focusing PIPBONG |
| 2 | Game ↔ browser linked-profile switch | Immediate profile switch (no multi-second lag) |
| 3 | Alt+Tab picker (Alt held) | No profile flip mid-picker; switch after Alt release |
| 4 | Alt+Tab away/back to linked target **without** focusing PIPBONG | Feature hotkeys work (keyboard + mouse side button); repeat 5× |
| 5 | **PIPBONG focused** → manual profile pick in list | Stays on chosen profile (no auto-switch fight — v0.8.331) |
| 6 | PIPBONG focus after auto default switch within ~2.5 s | Optional restore to last linked profile when applicable |
| 7 | Hold **Shift** + click-only workflow → release hotkey | Shift stays held in target app ([§8.6](#86-physical-keyboard-state-during-workflow-runs-mandatory--do-not-regress)) |
| 8 | Trigger **감시** + scoped **메인/서브만** foreground gate | Poll count idle when wrong window focused; resumes on correct focus |
| 9 | Block editor open | Hotkeys blocked; foreground auto-switch may defer; close editor → Alt+Tab scenario still passes |
| 10 | Empty window title game (process path binding) | Profile + capture bind; hotkeys work when game foreground |
| 11 | Browser foreground with game-like title substring | Default (or correct browser profile) — not a game profile whose exe is another app |

Also run policy sim after link: `build/policy-sim-report.txt` + `ProfileForegroundPolicySim` when present.

### 8.19 Feature list groups (mandatory — do not regress)

**Status:** Rewritten 2026-07-28 (v0.8.359). UI columns/headers unchanged; group **model + mutations** replaced fragile refresh-time repair.

| Layer | Rule |
| ----- | ---- |
| **Mutations** | `FeatureGroupMutation::*` only — `assignToGroup` sets `groupId` **and** `moveFeatures` into one contiguous block |
| **Display** | `FeatureListViewModel::buildRows` — panel `refresh()` builds rows from ViewModel; no consolidate on refresh |
| **Load** | `JsonSerializer` → `repairOnLoad` once (orphan ids, contiguous, prune empty) — **no** name merge |
| **Runs** | `groupMutationSkipFeatureIds()` = active workflow burst feature ids; consolidate may still move **other** features |
| **Sim** | `FeatureGroupLayoutSim` POST_BUILD with `PIPBONGPolicySim`; `scripts/run-policy-sim-postbuild.ps1` |

**Anti-patterns:** `repairFeatureGroupLayout` on refresh; `mergeDuplicateFeatureGroupsByName` hot path; set `groupId` without position move (v0.8.354–0.8.356).

Key files: `src/model/FeatureGroupMutation.*`, `src/ui/FeatureListViewModel.*`, `FeatureListPanel.cpp`, `JsonSerializer.cpp`, `src/tools/FeatureGroupLayoutSim.cpp`.

Cursor rule: `.cursor/rules/feature-list-groups.mdc`. Mistake log: [§9.6](#96-regression-mistake-log-오답노트--agents-only).

### 8.20 Hold mode latch and run continuation (mandatory — do not regress)

**Status:** User-confirmed fix v0.8.362 (2026-07-29). **홀드** must keep looping (workflow engine or `HoldKeyTapMultiplexer`) while the hook latch says the binding is down — not stop after one loop/tap because a poll misread `GetAsyncKeyState`.

#### Symptom

- Hold hotkey pressed: one tap or one workflow loop then stops while finger still down.
- Q/W/E/R simultaneous hold: sessions start/end in a burst (`live-session`: `hold start` → `hold tap` → `hold end` interleaved).
- Worse with **same-key** hold hotkey + KeyPress **탭** (synthetic KEYUP briefly clears async key state).

#### Root cause (v0.8.349–0.8.361 regression)

`shouldContinueRunSession`, worker fast-repeat hold checks, and hold-tap mux `shouldContinue` called **`reconcileHoldBindingDown`**. That API treated “hook `keyDown` true but `GetAsyncKeyState` false for one sample” as release and **immediately** emitted `hotkeyHoldEnded` — ending the session mid-hold. Earlier fixes (v0.8.294, v0.8.318, v0.8.349) addressed KEYUP timing and latch trust but **reintroduced** reconcile-on-poll in later hold/burst work.

#### Required architecture

| Layer | Rule |
| ----- | ---- |
| **Poll-safe read** | `HotkeyManager::isHoldBindingStillActiveForRun(featureId)` — physical down **or** hook latch `keyDown`/`buttonDown`; **no** emit |
| **Continue hold run** | `MainWindow::shouldContinueRunSession`, `configureWorkerFastRepeat` hold branch, `launchHoldKeyTapRun` mux callback → **`isHoldBindingStillActiveForRun` only** |
| **Latch reconcile** | `reconcileHoldBindingDown` — if physical down, heal latch; if latch down but physical not (yet), **`scheduleDeferredKeyboardHoldEnd` / `scheduleDeferredMouseHoldEnd`** (do not immediate emit on first miss) |
| **KEYUP path** | Hook KEYUP + deferred recheck still ends hold when key is truly released (unchanged) |

#### Anti-patterns (do not reintroduce)

- `shouldContinueRunSession` → `reconcileHoldBindingDown` (side effect: `hotkeyHoldEnded` during loop gap or tap pulse).
- Immediate `emitHotkeyHoldEnded` inside `reconcileHoldBindingDown` on a single `GetAsyncKeyState` failure while `keyDown` is still true.
- Using only `GetAsyncKeyState` for hold continuation when hook latch is the source of truth during swallowed hold keys.

#### Key files

- `src/app/HotkeyManager.h` / `.cpp` — `isHoldBindingStillActiveForRun`, `reconcileHoldBindingDown`, deferred hold-end
- `src/app/MainWindow.cpp` — `shouldContinueRunSession`, `reconcileHoldLatchForActiveHoldSessions`, `launchHoldKeyTapRun`, worker fast-repeat callbacks

Cursor rule: `.cursor/rules/hold-mode-latch.mdc`. Mistake log: [§9.6](#96-regression-mistake-log-오답노트--agents-only).

### 8.21 Architecture stabilization roadmap (mandatory — AI execution)

**Status:** Added 2026-07-29 (v0.8.365). **Agents-only** — execution backlog for 100% AI maintenance. **Not** user-facing (`UpdateLog` dev-only line when roadmap-only edits). Complements [§8.12](#812-session-run-policy-sim-dev-regression--automatic-on-every-pipbong-link) (policy sim) and [§8.17](#817-profile-auto-switch-mandatory--do-not-regress) manual regression sheet.

**Cursor rule:** `.cursor/rules/architecture-stabilization-roadmap.mdc` (always applied — read §8.21 before run/session/foreground/hotkey/MainWindow work).

#### Why this roadmap exists (structural weakness)

PIPBONG is not “one bug away” from stable — **several subsystems change together** on every feature run:

| Coupled concern | What goes wrong when it drifts |
| --------------- | ------------------------------ |
| Foreground HWND + profile binding | Wrong profile, dead hotkeys, capture on background window ([§8.15](#815-alt-tab-foreground-sync-and-feature-hotkey-latch-mandatory--do-not-regress), [§9.6](#96-regression-mistake-log-오답노트--agents-only)) |
| Global `ScreenCapture` vs per-session target | Stale HWND, wrong game/launcher, UI thread writes during worker poll |
| `m_runSessions` + N× `WorkflowEngine` | Stutter, GUI hang, timer-on-worker-thread ([§9.6](#96-regression-mistake-log-오답노트--agents-only) v0.8.363) |
| LL hook latch vs physical keys | Alt+Tab hotkey death, hold ends mid-finger ([§8.20](#820-hold-mode-latch-and-run-continuation-mandatory--do-not-regress)) |
| GUI-thread heavy work | Profile switch freeze, false **응답 없음** ([§8.18](#818-live-session-log-mandatory--응답없음--force-kill-diagnosis)) |

**Goal:** Reduce **cross-layer coupling** so a single foreground/capture/hotkey change does not require scattered `MainWindow` fixes.

#### North-star principles (every phase)

| # | Principle | Enforcement |
| - | --------- | ----------- |
| P1 | **One authority per question** — “may run?”, “which HWND?”, “is hold down?” | `SessionRunPolicy`, `ForegroundRunGate`, `HotkeyManager` latch APIs — not duplicate bools in `MainWindow` |
| P2 | **Worker does work; GUI does chrome** — capture/match/input on worker; lists/logs/timers on GUI thread only | `Qt::QueuedConnection`, `QMetaObject::invokeMethod(..., QueuedConnection)`; grep audit in Phase R2 |
| P3 | **Session owns capture title/HWND** for run lifetime | `FeatureRunSession::lockedCaptureTargetTitle`, worker `ExecutionContext` refresh — not UI `ScreenCapture::setTargetWindow` per poll |
| P4 | **Policy before code** — new session/foreground/hold rule → `SessionRunPolicy` + sim scenario in same task | POST_BUILD `PIPBONGPolicySim` / `FeatureGroupLayoutSim` |
| P5 | **No drive-by MainWindow growth** — new run logic → controller or `src/app/*Controller*` / `SessionRunPolicy` | Phase R5 decomposition |
| P6 | **Regressions become §8.x + `.mdc`** when user-confirmed multi-attempt ([§9.6](#96-regression-mistake-log-오답노트--agents-only)) | Same task as fix |

#### Baseline already shipped (do not re-litigate)

| Layer | Symbols / docs | Notes |
| ----- | -------------- | ----- |
| Foreground detect | `ForegroundWindowMonitor`, `ProfileForegroundResolver`, `ProfileSwitchCoordinator` | [§8.17](#817-profile-auto-switch-mandatory--do-not-regress) |
| Run gates | `ForegroundRunGate`, `RunSessionController`, `TargetWindowController` | v0.8.332+ |
| Session policy | `SessionRunPolicy`, `PIPBONGPolicySim`, POST_BUILD | [§8.12](#812-session-run-policy-sim-dev-regression--automatic-on-every-pipbong-link) |
| Hold latch | `isHoldBindingStillActiveForRun`, deferred hold-end | [§8.20](#820-hold-mode-latch-and-run-continuation-mandatory--do-not-regress) |
| Alt+Tab hotkeys | `resetHookLatchState`, `maybeResetHotkeyLatchForForeground` | [§8.15](#815-alt-tab-foreground-sync-and-feature-hotkey-latch-mandatory--do-not-regress) |
| Multi-session | `m_runSessions`, per-profile background sessions | v0.8.342+ |
| Diagnostics | `LiveSessionLog`, `AppStutterProfiler` | [§8.18](#818-live-session-log-mandatory--응답없음--force-kill-diagnosis), [§8.14](#814-app-stutter-profiling-mandatory--pipbong-lag--ui-stall-diagnosis) |

#### Progress tracker (update this table when closing a roadmap task)

| Phase | Name | Status | Target version (first ship) | Notes |
| ----- | ---- | ------ | --------------------------- | ----- |
| **R0** | Roadmap + agent gates | **Done** | 0.8.365 | This section + `.cursor/rules/architecture-stabilization-roadmap.mdc` |
| **R1** | Policy surface completeness | **Done** | 0.8.381 | R1.2 coalesce/debounce via `SessionRunPolicy` + `RunLifecycleCoordinator` |
| **R2** | GUI / worker boundary | **Done** | 0.8.382 | R2.3 coalesce; manual Q/W/E/R + trigger 감시 + Alt+Tab/Shift — user verified 2026-07-30 |
| **R4** | Hotkey / input state machine | **Done (code)** | 0.8.294+ | R4.4 skipped; manual Alt+Tab 5× + Shift §8.17 — user |
| **R5** | MainWindow decomposition | **In progress** | 0.8.401 (local) | Lifecycle, history, update, package, shutdown, transfer/batches, run UI/context, document/profile transition and CRUD, profile-list presentation, metadata recovery, target details/actions/center-pin/capture routing, input interruption, mouse-lock, foreground orchestration and session input cleanup and feature hotkey dispatch and trigger monitor persistence/supervision and trigger preemption and workflow execution presentation and auxiliary dialog ownership/profile binding and window shell status/tray/exit/topmost and workspace widget/layout assembly and first-template ROI transactions and run-session resources/repeat configuration and Hold-tap launch/completion/deferred UI and native chrome/settings orchestration and owned GUI diagnostic snapshot/provider lifetime separated; workspace editor binding/selection preferences/auto-selection/run-visual projection separated; MainWindow remains 2,495 physical lines and the shell objective is unfinished. History command/error publication and operation/controller/activity lifetime now live in the history action layer. Owner-scoped mouse claim arbitration and context-derived frames replace the global capture/refcount path. ROI preview close/query/selection/action callbacks carry caller leases and publication generations; native geometry/target lookup remain unverified. Direct transfers now lease models and guard callback/owner lifetime with profile-scoped stop dispatch. Library command/dialog/drag/result/preview orchestration separated with caller and post-checkpoint guards. Target-panel controls/render/timer ownership separated with source/lifetime guards. File/Help menu and document/package modal actions separated; package import staging/rebase/worker preparation and failure retention added; remaining shell composition, run pointer feedback now uses owned physical client frames and bounded capture leases; native clip/hook behavior, ROI flash/legacy capture writes and R5.5 native Alt+Tab/input verification remain pending |
| **R6** | Automated workflow dry-run | **Done (v0.8.380)** | 0.8.375+ | R6.2 complete; 2026-11-08 adds engine lifetime/cancel, invalid JSON/formula, concurrent template and update digest checks; R6.3 overlay link deferred |
| **R7** | Concurrency product policy | **Done** | 0.8.400 | R7.1–R7.2 shipped; R7.3 hard cap **deferred** until hang repro (§11 v0.8.400) |

**Agent task pick rule:** On user request for stability/performance/hang/hotkey/capture — complete the **lowest-numbered phase** with status **Partial** or **Not started** unless the user names a specific symptom (then fix symptom **and** land the matching work package below).

---

#### Phase R1 — Policy surface completeness

**Objective:** Every run/foreground/hold/trigger decision is reachable from `SessionRunPolicy` + existing controllers; `MainWindow` only wires signals.

| Work package | Actions | Done when |
| ------------ | ------- | --------- |
| **R1.1** Inventory | Grep `MainWindow.cpp` for `runForegroundGate`, `GetForegroundWindow`, `setTargetWindow`, `finishRunSession`, `reconcileRunSessions` — list call sites | **Done** — inventory table below (v0.8.374) |
| **R1.2** Delegate | Move any remaining gate math into `SessionRunPolicy` or `ForegroundRunGate` | **Done** — `shouldCoalesceRunUiUpdates` / `runUiDebounceIntervalMs` + `RunLifecycleCoordinator::shouldCoalesceRunUi` (v0.8.381) |
| **R1.3** Sim scenarios | Add `SessionRunPolicySim` cases: multi-hold + trigger monitoring + profile switch deferred + background-profile sessions | **Done** — multi-session roadmap scenarios (v0.8.371); deferred/background cases still optional |
| **R1.4** Docs | When a row in [§8.17](#817-profile-auto-switch-mandatory--do-not-regress) manual sheet changes, update sheet in same task | Sheet matches behavior |

**Out of scope:** OpenCV matching changes, UI redesign.

**R1.1 MainWindow gate/capture inventory (2026-07-29, v0.8.374):**

| Concern | `MainWindow.cpp` | Authority / notes |
| ------- | ---------------- | ----------------- |
| `runForegroundGateActive` | ~12 refs; builds `ForegroundRunGate::GateInput` | `ForegroundRunGate` — no parallel gate bools on `MainWindow` |
| `GetForegroundWindow` | **0** | `ForegroundWindowMonitor::currentState()` only ([§8.17](#817-profile-auto-switch-mandatory--do-not-regress)) |
| `finishRunSession` | ~22 call sites | Session teardown + UI; ends with `reconcileRunSessionsWithForegroundGate` |
| `reconcileRunSessionsWithForegroundGate` | 4521, 4524, 6212, impl. 7759 | Scoped-target wait/resume; stop engines when gate closes |
| `refreshSessionCaptureTarget` | 8393 (`sessionCaptureTargetTitleW` when `refreshCaptureBinding`), 8528/8573 (trigger **감시** migration in `syncEffectiveTargetWindowTitleToCapture`) | **Not** on ImageFind poll UI callback path |
| `sessionCaptureTargetTitleW(..., refresh)` | `false` on repeat iteration when lock set (v0.8.372); trigger relaunch skips when locked (v0.8.373) | Locks at session start via `applySessionCaptureTarget` / `resolveRunCaptureTargetTitleW` |
| `ScreenCapture::setTargetWindow*` | Profile switch, `applySessionCaptureTarget`, `refreshSessionCaptureTarget`, `launchWorkflowRun` worker prep | Global capture for idle UI; worker polls use `ExecutionContext` |
| `SessionRunPolicy` | `sessionPolicyInputFrom`, burst/coalesce/early-lock | POST_BUILD `PIPBONGPolicySim` |

**Key files:** `SessionRunPolicy.*`, `SessionRunPolicySim.cpp`, `ForegroundRunGate.*`, `RunSessionController.*`, `MainWindow.cpp`.

---

#### Phase R2 — GUI / worker boundary hardening

**Objective:** Zero worker-thread GUI mutations; coalesced UI under load (multi-session, hold burst, trigger watch).

| Work package | Actions | Done when |
| ------------ | ------- | --------- |
| **R2.1** Signal audit | `rg -n "invokeMethod|Qt::DirectConnection|startTimer|QTimer::" src/app/MainWindow.cpp src/core/workflow/WorkflowEngine.cpp src/app/HotkeyManager.cpp` — document each hit | Spreadsheet or §11 list; every worker→GUI path is `QueuedConnection` or `invokeMethod(..., QueuedConnection)` |
| **R2.2** `WorkflowEngine` connections | All signals to `MainWindow` that touch UI state: **QueuedConnection** only | Grep confirms; no `DirectConnection` on cross-thread slots |
| **R2.3** Coalesced run UI | `applyRunUiState`, `updateRunUiState`, `flushWorkerFastRepeatUi`, feature-list hold refresh — single debounce/coalesce when `SessionRunPolicy::shouldCoalesceRunUiUpdates()` | **Done (code)** — policy + debounce intervals + `RunLifecycleCoordinator::requestRunUiRefresh` (v0.8.381); manual repro still §8.21 R2 checklist |
| **R2.4** Engine teardown queue | `finishRunSession` / `abandonSessionEngine` / `schedulePruneAbandonedEngines` — never block GUI on `wait()`; bounded stop only ([§9.6](#96-regression-mistake-log-오답노트--agents-only) profile switch) | Profile switch + 4 sessions: UI responsive &lt; 1 s perceived |
| **R2.5** Static guard (optional) | `Q_ASSERT(qApp->thread() == QThread::currentThread())` in debug builds for `applyRunUiState` entry (or `CrashReporter::noteBreadcrumb` only) | Debug build catches regressions in dev |

**R2.1 signal audit (2026-07-29, v0.8.366):**

| Area | Finding |
| ---- | ------- |
| `src` | **No** `Qt::DirectConnection` on cross-thread slots (grep clean). |
| `MainWindow::connectSessionEngine` | All `WorkflowEngine` → `MainWindow` handlers use `Qt::QueuedConnection`. |
| `WorkflowEngine` worker | `finished` emitted via `invokeMethod(..., QueuedConnection)`; other engine signals emitted from worker thread rely on queued connections to GUI. |
| `HotkeyManager` | Hook thread → `emitHotkey*` via `invokeMethod(..., QueuedConnection)`. |
| `MainWindow::configureWorkerFastRepeat` | `onIterationComplete` and foreground-gate UI updates marshaled to GUI (`QueuedConnection`); `repeatRemaining` decremented with `std::atomic`. |
| Timers | `QTimer` / `singleShot` on `MainWindow` / `HotkeyManager` only from GUI-thread code paths (not from `WorkflowEngine` worker). |

**Manual verify (required for R2 close):**

1. Hold Q/W/E/R together 10 s → release — no hang dialog; hotkeys work after.
2. Trigger **감시** + 2 hold features — CPU watch optional; no `GUI_HANG_DETECTED` in `live-session/latest.log`.
3. §8.17 rows 7–8 (Shift hold + scoped trigger gate).

**Agent checklist (WP2 / WP5 — user must confirm on Windows):** Run items 1–3 above plus §8.17 row 4 (Alt+Tab 5× without focusing PIPBONG). Log pass/fail in chat or `live-session/latest.log` if hang.

**Anti-patterns:** `scheduleWorkerFastRepeatUiFlush()` from worker without queue; synchronous `refreshWorkflowEditor` on every loop iteration with 4 sessions.

**Key files:** `MainWindow.cpp`, `WorkflowEngine.cpp`, `FeatureListPanel.cpp`, `LogPanelWidget.cpp`.

---

#### Phase R3 — Session-scoped capture contract

**Objective:** During an active worker poll loop, **only** that session’s `ExecutionContext` changes capture target; global `ScreenCapture` is for idle UI/pickers only.

| Work package | Actions | Done when |
| ------------ | ------- | --------- |
| **R3.1** Contract doc | In `FeatureRunSession` / `ExecutionContext` header comments: locked title, refresh rules, sub/main fallback | **Done** — header comments + §8.21 cross-ref (v0.8.374) |
| **R3.2** Remove UI hot-path writes | `onBlockImageFindAttempt` and similar: **no** `ScreenCapture::setTargetWindowTitle` on worker callback path (already partial — verify zero) | Grep clean on poll hot path — **verified 2026-07-29** (`onBlockImageFindAttempt` UI-only; poll uses `ExecutionContext::setTargetWindowTitleForWorker`) |
| **R3.3** `refreshSessionCaptureTarget` | Only on session start, foreground migration, profile switch — not every ImageFind attempt | Log/throttle proof in dev (optional breadcrumb) |
| **R3.4** Match test / editor | `ImageFindEditor` match test uses same session rules as run (foreground activate policy documented) | Parity note in §8.5 or ImageFind handover |
| **R3.5** Sim / policy | `SessionRunPolicy::isCapturingWorkflowBurst` + trigger yield rules stay aligned with `ImageFindBlock` poll | Policy sim includes burst + trigger monitor idle |

**Manual verify:** Main window closed → sub launcher focused → in-game client appears — trigger monitor migrates capture without focusing PIPBONG (§8.17 row 10 empty-title/path if applicable).

**Key files:** `ScreenCapture.cpp`, `ExecutionContext.cpp`, `ImageFindBlock.cpp`, `MainWindow.cpp` (`refreshSessionCaptureTarget`, `resolveRunCaptureTargetTitleW`).

---

#### Phase R4 — Hotkey and input state machine

**Objective:** Predictable ordering: foreground sync → latch reset → session gate → run start; no reconcile-with-side-effects on poll paths.

| Work package | Actions | Done when |
| ------------ | ------- | --------- |
| **R4.1** Ordering diagram | Maintain ASCII flow in this section (below) when behavior changes | Updated in same task as hook/foreground edits |
| **R4.2** `ensureForegroundReadyForFeatureHotkey` | Single entry; no duplicate profile/capture sync elsewhere on hotkey path | Toggle hotkey calls `ensureForegroundReadyForFeatureHotkey` before `startFeatureRun` (v0.8.375); Hold uses same via `prepareForegroundForHoldBurst`; [§8.15](#815-alt-tab-foreground-sync-and-feature-hotkey-latch-mandatory--do-not-regress) manual 5× Alt+Tab |
| **R4.3** Hold continuation | **Only** `isHoldBindingStillActiveForRun` on continue paths — never `reconcileHoldBindingDown` ([§8.20](#820-hold-mode-latch-and-run-continuation-mandatory--do-not-regress)) | **Verified 2026-07-29** — see audit below |
| **R4.4** Optional `HotkeyLatchController` | If `HotkeyManager` + `MainWindow` latch resets still scattered: thin class owning `resetHookLatchState` triggers | Only if R4.2–R4.3 still touch 3+ files per bug |
| **R4.5** Physical keyboard | No regression on [§8.6](#86-physical-keyboard-state-during-workflow-runs-mandatory--do-not-regress) | Manual row 7 §8.17 |

**R4.3 hold latch audit (2026-07-29, v0.8.374):**

| Check | Result |
| ----- | ------ |
| `shouldContinueRunSession` (Hold) | Uses `HotkeyManager::isHoldBindingStillActiveForRun` only — no `reconcileHoldBindingDown` |
| `scheduleRepeatIteration` | Explicit comment: no `reconcileHoldBindingDown` (loop-interval / same-key Tap race) |
| `reconcileHoldBindingDown` | Only `reconcileHoldLatchForActiveHoldSessions` (periodic UI reconcile), not continue paths |

**Hotkey / run start ordering (canonical):**

```
User hotkey (hook)
  → FeatureHotkeyGate (dialogs only)
  → ensureForegroundReadyForFeatureHotkey
       → applyProfileSwitchFromForegroundState (if needed)
       → adoptForegroundLinkedCaptureIfMatched / sync capture
       → maybeResetHotkeyLatchForForeground
  → runForegroundGateActive / scoped gate
  → startFeatureRun → worker with session clone + locked capture title
```

**Anti-patterns:** `resetHookLatchState` every foreground tick; `reconcileHoldBindingDown` in `shouldContinueRunSession`; `AttachThreadInput` ([§8.6](#86-physical-keyboard-state-during-workflow-runs-mandatory--do-not-regress)).

**Key files:** `HotkeyManager.cpp`, `MainWindow.cpp`, `FeatureHotkeyGate.cpp`, `ForegroundWindowMonitor.cpp`.

---

#### Phase R5 — MainWindow decomposition

**Objective:** `MainWindow` = shell (menus, layout, signal wiring); run lifecycle in dedicated coordinator.

| Work package | Actions | Done when |
| ------------ | ------- | --------- |
| **R5.1** Size budget | Track `MainWindow.cpp` line count in §11 when touching — goal **&lt; 2500** lines long-term (informal) | Reported on each R5 task |
| **R5.2** `RunLifecycleCoordinator` (new) | Owns: `startFeatureRun`, `stopFeatureRun`, `finishRunSession`, run session registry mutations, `applyRunUiState` orchestration | **Done (v0.8.400)** — `onEngineFinished`, repeat/trigger launch paths, `launchWorkflowRun`; registry + hold-burst (v0.8.389–0.8.392) |
| **R5.3** UI refresh facade | `RunUiPublisher` or methods on coordinator: feature list run chrome, workflow panel run state — coalesced | **Done (code)** — `requestRunUiRefresh` debounce + `applyRunUiState` on coordinator (v0.8.386); `MainWindow` thin wrappers + timer |
| **R5.4** No new cross-deps | Controllers (`ProfileSwitchCoordinator`, `RunSessionController`, …) do not call `MainWindow` back — signals only | **Done (v0.8.387)** — audit below; wired missing `ProfileSwitchCoordinator::flushDeferredProfileSwitchIfIdle`; `RunSessionController` run UI via `requestRunUiRefresh` |
| **R5.5** Regression | Full [§8.17](#817-profile-auto-switch-mandatory--do-not-regress) sheet after each R5 merge chunk | **Re-verify** — user Alt+Tab spam + trigger 감시 → GUI hang (v0.8.400); fixed v0.8.401 defer auto profile switch during trigger watch; §8.17 manual still needed |

**R5.4 controller ↔ MainWindow dependency audit (2026-07-30, v0.8.387):**

| Component | Includes `MainWindow.h`? | Calls `MainWindow` API? | Wiring |
| --------- | ------------------------ | ------------------------- | ------ |
| `ProfileSwitchCoordinator` | No | No — `HostCallbacks` only | `MainWindow` ctor sets lambdas (`executeProfileSwitch`, capture hints, deferred flush) |
| `RunSessionController` | No | No — `HostCallbacks` + `FinishGateCallbacks` | Foreground gate reconcile, launch hooks, `requestRunUiRefresh` for run UI |
| `TargetWindowController` | No | No — `HostCallbacks` only | Capture sync, auto-save, default-profile guard |
| `RunLifecycleCoordinator` | Yes | Yes — `friend`; orchestrates run lifecycle | Intentional R5.2–R5.3 surface; not a passive controller |
| `ForegroundRunGate` | No | No | Win32 helpers only |

Grep: `src/app/*Controller*.cpp` and `ProfileSwitchCoordinator.cpp` contain **no** `MainWindow::` static calls and **no** `#include "app/MainWindow.h"`.

**Key files:** `MainWindow.cpp`, `RunSessionController.*`, new `RunLifecycleCoordinator.*` (name may vary).

---

#### Phase R6 — Automated workflow dry-run (Stage 2)

**Objective:** Headless `WorkflowRunner` tests without OpenCV UI — block order, loop regions, ImageFind failure branches, trigger handoff.

| Work package | Actions | Done when |
| ------------ | ------- | --------- |
| **R6.1** Design | `PIPBONGWorkflowDryRunSim` target: mock `ScreenCapture` + stub `ImageMatcher` returning scripted peaks | **Partial (v0.8.400)** — injected haystack + dry-run overlays; `StubImageMatcher` link still backlog (not required for R5/R7 close) |
| **R6.2** Scenarios | JSON or C++ tables: return-to-previous ImageFind, retry-after-next, trigger monitor→action primed match, loop region exit | **Done (v0.8.380)** — all listed branches in `WorkflowDryRunSim.cpp` |
| **R6.3** Block dependencies | Isolate `WorkflowRunner` from widgets — link only `core/workflow` + mocks | No Qt Widgets in sim exe |
| **R6.4** Handover | Extend [§8.12](#812-session-run-policy-sim-dev-regression--automatic-on-every-pipbong-link) Stage 2 paragraph with symbols | **`scripts/run-workflow-dry-run.ps1`** (manual); **`run-workflow-dry-run-postbuild.ps1`** + `PIPBONG_RUN_WORKFLOW_DRY_RUN_ON_BUILD` (v0.8.378); skip `PIPBONG_SKIP_WORKFLOW_DRY_RUN=1` |

**Blocked until:** R2–R3 stable (avoid testing moving contracts). **Can start R6.1 design in parallel.**

**Key files:** `WorkflowRunner.cpp`, `WorkflowEngine.cpp`, `src/tools/WorkflowDryRunSim.cpp`, `scripts/run-policy-sim-postbuild.ps1`.

**R6.1 design (2026-07-29, v0.8.375):**

| Layer | Role |
| ----- | ---- |
| `PIPBONGWorkflowDryRunSim` | Headless exe; `WorkflowRunner` scenarios: Wait, loop-region, ImageFind match + return-to-previous (v0.8.379) |
| `ScreenCapture` injection (v0.8.379) | `setInjectedImageFindHaystackForDryRun` + `setRunWithoutTargetWindowOverrideForDryRun`; env `PIPBONG_WORKFLOW_DRY_RUN` skips ROI flash / match-feedback capture hooks |
| `StubImageMatcher` (planned) | Scriptable peak confidence + center per poll index |
| Scenarios (planned) | ImageFind retry-after-next, trigger monitor→action primed handoff |
| Build | `cmake --build build --config Release --target PIPBONGWorkflowDryRunSim`; POST_BUILD after PIPBONG link when `PIPBONG_RUN_WORKFLOW_DRY_RUN_ON_BUILD` ON (v0.8.378) |

---

#### Phase R7 — Concurrency product policy (optional)

**Objective:** Document and optionally enforce **supported** concurrent combinations (e.g. N hold + M trigger watches).

| Work package | Actions | Done when |
| ------------ | ------- | --------- |
| **R7.1** Matrix | Table: run mode × run mode → supported / best-effort / unsupported | **Done (doc)** — matrix below (v0.8.375); no runtime warnings yet |
| **R7.2** UI hints | Korean tooltip when starting 4th simultaneous session (performance) | **Done (code)** — transient title-bar hint when `m_runSessions.size() >= 4` at start (v0.8.388) |
| **R7.3** Hard caps | Only if data shows hangs — soft queue for `startFeatureRun` | **Deferred (v0.8.400)** — no runtime cap; add soft queue + sim only after user hang repro with 4+ sessions |

**R7.1 concurrency matrix (best-effort, 2026-07-29; perf hints v0.8.381):**

| Session A | Session B | Support | Perf hint (user-facing) |
| --------- | --------- | ------- | ----------------------- |
| Hold | Hold | **Supported** | Q/W/E/R together; coalesced UI; capture mutex serializes ImageFind |
| Hold | Trigger **감시** | **Best-effort** | Watch polls yield during other features' capture burst |
| Hold | Trigger **동작** | **Best-effort** | Trigger action may preempt/pause other sessions |
| Trigger **감시** | Trigger **감시** | **Supported** | Multiple monitors; serialized capture |
| N회/무한 반복 | Hold | **Supported** | Independent engines per feature |
| Same feature twice | — | **Unsupported** | One session per feature id |
| **4+ active sessions** | any | **Best-effort** | Run UI updates debounce up to ~160 ms; expect brief list/chrome lag under heavy simultaneous hold |

---

#### Agent workflow (every roadmap task)

| Step | Action |
| ---- | ------ |
| 1 | Read this section + update **Progress tracker** row when phase advances |
| 2 | Implement **one work package** (or user-scoped symptom mapped to WP) |
| 3 | Add `SessionRunPolicySim` / layout sim scenarios when policy changes |
| 4 | Run `.\scripts\build-release.ps1`; confirm POST_BUILD policy sim OK |
| 5 | Manual rows from phase “Manual verify” + relevant §8.17 lines |
| 6 | If multi-attempt user-confirmed bug: [§9.6](#96-regression-mistake-log-오답노트--agents-only) + §8.x/.mdc |
| 7 | §11 changelog + version bump; user summary [§9.7](#97-task-close-user-summary-mandatory--agents-only) |

#### Grep shortcuts (Windows repo root)

```powershell
# Worker → GUI risk
rg -n "invokeMethod|DirectConnection|startTimer" src/app/MainWindow.cpp src/core/workflow/

# Global capture mutation from UI during run
rg -n "setTargetWindow|setTargetWindowTitle" src/app/MainWindow.cpp

# Hold continue must not reconcile
rg -n "reconcileHoldBindingDown" src/app/MainWindow.cpp src/app/HotkeyManager.cpp

# Policy bypass
rg -n "runForegroundGateActive|finishForegroundSessionGate" src/app/MainWindow.cpp
```

---

### 8.13 Settings and edit dialogs (mandatory — grouped + tooltips)

**Status:** Verified working on Windows (2026-07). Extended 2026-07-24 (v0.8.308) to **all** settings and edit dialogs — not only **프로그램 설정**.

**Policy:** Options grouped by **category / kind** in `QGroupBox` sections; detailed help on **tooltips**; at most one muted intro line; long dialogs use `QScrollArea`. Shared helpers: `src/ui/UiSettingsLayout.h`. Cursor rules: `.cursor/rules/settings-edit-dialog-layout.mdc`, `.cursor/rules/program-settings-dialog.mdc`.

#### Program settings (`ProgramSettingsDialog`)

| Group | Contents |
| ----- | -------- |
| **기능 실행** | Auto-select running feature, profile-switch focus to target window, run without target window, log max lines |
| **시작·종료** | Windows startup launch, close to tray |
| **업데이트** | Periodic update check + interval, auto-install |
| **권한·호환** | Run as administrator (+ elevated status when applicable) |
| **템플릿 매칭** | ImageFind capture mode combo |
| **화면 표시** | Default click/run feedback, window-pick animation (summary + **설정…**) |
| **진단** | App stutter profiler (**앱 스터터 진단**, default OFF) |

#### Feature edit (`FeatureEditDialog`)

| Group | Contents |
| ----- | -------- |
| **기본** | Enabled, name |
| **단축키** | Binding, extra-modifier opt-in |
| **타겟** | Capture scope, scoped-foreground gate |
| **동작 방식** | Run mode, repeat / exit / loop interval / trigger options |
| **실행 중 동작** | User-input interrupt, pointer feedback, mouse restore |
| **마우스·탐색** | Early-loop mouse lock, ROI correction, first-run ROI edit |

#### Profile / block editors

| Dialog | Groups |
| ------ | ------ |
| `ProfileEditDialog` | 프로필, 타겟 창 (메인 / 서브) |
| `ImageFindEditor` | 매칭 설정, 템플릿, 탐색 ROI, 감지 피드백 |
| `ClickEditor` | 대상, 좌표, 동작 설정, 기능 실행 |
| `KeyPressEditor` | 키 입력, 조합키 |
| `WaitEditor` | 대기 시간 |

**Adding options:** correct group; short Korean label; `setToolTip` on control; optional group tooltip; persist via `ProgramSettings` / model JSON.

**Anti-patterns:** flat 15+ row forms; per-row `HintLabel` walls; long labels duplicating tooltips; `changeEvent` → `setStyleSheet`.

### 8.15 Alt+Tab foreground sync and feature hotkey latch (mandatory — do not regress)

**Status:** Verified working on Windows (2026-07-24, **v0.8.293–v0.8.294**). User-confirmed fix for: main target focused → hotkeys work → Alt+Tab away → Alt+Tab back → hotkeys **dead** until PIPBONG focused once.

#### Symptom (exact repro)

1. Start PIPBONG; run and focus the profile **주 대상** window — feature hotkeys work.
2. Alt+Tab to another app (browser, etc.), then Alt+Tab back to the main target.
3. Feature hotkeys do **nothing** (keyboard toggle and mouse side-button bindings).
4. Focus PIPBONG once, return to target — hotkeys work again.

This is **not** the same bug as user-held Shift release on workflow end ([§8.6](#86-physical-keyboard-state-during-workflow-runs-mandatory--do-not-regress)). It is also **not** fixed by capture/profile sync alone — hook **latch** state must be reset.

#### Root cause (two layers — both required)

| Layer | Mechanism | Wrong diagnosis (오답) |
| ----- | --------- | ------------------------ |
| **Foreground delivery / binding** (v0.8.293, v0.8.330) | `ForegroundWindowMonitor` queues WinEvent on GUI thread; empty-caption games need **process path** not title; `FeatureHotkeyGate` must **not** block `applyProfileSwitchFromForegroundState` | “Only fix `ScreenCapture` HWND” or “user must focus PIPBONG once to heal” |
| **Hook latch stuck** (v0.8.294 — primary for Alt+Tab) | `WH_KEYBOARD_LL` / `WH_MOUSE_LL` may **miss KEYUP / button UP** during Alt+Tab shell transit → internal latch diverges from physical state | “Toggle `armed` / mouse `buttonDown` will self-heal” |

**Toggle latch failure mode** (`HotkeyManager::handleKeyboardHookEvent`):

- After a successful fire: `entry.armed = false` (line ~632).
- Next KEYDOWN while `!entry.armed`: event is **swallowed**, feature does **not** run (lines ~620–624).
- KEYUP sets `entry.armed = true` again (lines ~636–639) — **only if the hook receives KEYUP**.

**Mouse latch failure mode:** `MouseBindingEntry::buttonDown` stays `true` → subsequent clicks ignored until UP is seen.

**Why PIPBONG focus “healed” it:** incidental Alt release, focus change, or key/button events reset latch or forced a full foreground resync path.

#### Required architecture

| Layer | Responsibility |
| ----- | -------------- |
| **`ForegroundWindowMonitor`** | Sole Win32 foreground detector: `SetWinEventHook(EVENT_SYSTEM_FOREGROUND)` → `QMetaObject::invokeMethod` → `onWinEvent` → coalesced `foregroundChanged(ForegroundWindowState)`; `altModifierReleased` on Alt edge; `currentState()` for gates — **no** `MainWindow` poll timer |
| **`onForegroundStateChanged`** | Central coordinator: profile switch via `applyProfileSwitchFromForegroundState`; capture adopt; `maybeResetHotkeyLatchForForeground`; `finishForegroundSessionGate` |
| **`onForegroundAltModifierReleased`** | `flushDeferredProfileSwitchIfIdle()` + `resetHookLatchState()` |
| **`HotkeyManager::resetHookLatchState`** | `hold keyDown=false`, `toggle armed=true`, `mouse buttonDown=false`; **does not** emit `hotkeyHoldEnded` (safe recovery from missed UP) |
| **`maybeResetHotkeyLatchForForeground(HWND)`** | Reset latch **once per new** linked-target foreground root HWND (`m_lastHotkeyLatchResetForegroundHwnd`); skip PIPBONG/shell transient; skip when foreground is not profile main/sub |
| **`ensureForegroundReadyForFeatureHotkey`** | Called from `onHotkeyTriggered` / `onHotkeyHoldStarted` **before** run: linked profile switch, deferred flush, capture adopt/sync, latch reset, session gate reconcile — **no** redundant full foreground poll |
| **`finishForegroundSessionGate`** | After HWND/profile/capture refresh: flush deferred switch (when Alt not held), `reconcileRunSessionsWithForegroundGate`, resume scoped-target waits, trigger monitor engines |
| **Empty title games** | `profileIdForForegroundHwnd`, `healLinkedTargetProcessPathFromForeground`, `adoptForegroundLinkedCaptureIfMatched` — match by **exe path** when window title is empty |

#### Code reference (canonical — v0.8.294)

**Latch reset API** (`HotkeyManager.cpp`):

```cpp
void HotkeyManager::resetHookLatchState() {
    for (HoldBindingEntry& entry : m_holdBindings) {
        entry.keyDown = false;
    }
    for (ToggleBindingEntry& entry : m_toggleBindings) {
        entry.armed = true;
    }
    for (MouseBindingEntry& entry : m_mouseBindings) {
        entry.buttonDown = false;
    }
}
```

**Foreground coordinator** (`MainWindow::onForegroundStateChanged`):

1. Early-out when active profile already matches resolved foreground → `applyForegroundCaptureHints` + `finishForegroundSessionGate`.
2. `applyProfileSwitchFromForegroundState(state)` (profile auto-switch).
3. If not PIPBONG foreground → `adoptForegroundLinkedCaptureIfMatched()` or `syncEffectiveTargetWindowTitleToCapture()` → `maybeResetHotkeyLatchForForeground(state.rootHwnd)`.
4. `finishForegroundSessionGate()`.

**Alt release** (`onForegroundAltModifierReleased`): `flushDeferredProfileSwitchIfIdle()` + `resetHookLatchState()`.

**Per-HWND latch reset** (`maybeResetHotkeyLatchForForeground`): only when `profileMainOrSubForegroundActive()` or `foregroundProfileMatchesActive()`; dedupe with `m_lastHotkeyLatchResetForegroundHwnd`.

**Hotkey entry resync** (`ensureForegroundReadyForFeatureHotkey`): full profile + capture pipeline then `maybeResetHotkeyLatchForForeground(foregroundRootHwnd())`.

#### Anti-patterns (known failures — do not reintroduce)

| Do not | Why |
| ------ | --- |
| Rely on capture HWND sync only (v0.8.289–0.8.292) | Alt+Tab back can leave toggle `armed=false` or mouse `buttonDown=true` — hooks still swallow hotkeys |
| `PostMessageW` as sole foreground sync delivery (pre-0.8.293) | UI handler may not run; profile/capture stay stale until PIPBONG focused |
| Gate `applyProfileSwitchFromForegroundState` on `FeatureHotkeyGate` | Edit dialogs block hotkeys correctly, but foreground auto-switch must still run |
| Call `resetHookLatchState` on every foreground poll tick | Resets hold `keyDown` mid-physical-hold; use Alt-release edge + once-per-HWND on linked target return |
| Emit `hotkeyHoldEnded` from latch reset | Would stop hold sessions when recovering from missed UP during Alt+Tab |
| Require user to focus PIPBONG after Alt+Tab | Documented user-facing failure mode — not acceptable UX |

#### Manual verification (required before closing hotkey / foreground / profile-switch tasks)

1. Bind a feature hotkey (keyboard **toggle** and mouse **side button**).
2. Focus main target → hotkey runs.
3. Alt+Tab away and back **without ever focusing PIPBONG** → hotkey runs immediately.
4. Repeat 5×; test with empty window title game if available (LOL).
5. Hold-mode hotkey: physical hold still works; Alt+Tab during hold does not leave a phantom hold session ([§8.6](#86-physical-keyboard-state-during-workflow-runs-mandatory--do-not-regress)).
6. Open block editor → hotkeys blocked (`FeatureHotkeyGate`); close editor → Alt+Tab scenario still passes.

#### Key files

- `src/app/ForegroundWindowMonitor.h` / `.cpp` — WinEvent hook, `ForegroundWindowState`, `foregroundChanged` / `altModifierReleased`
- `src/app/ProfileForegroundResolver.h` / `.cpp` — `resolve`, `profileIdForProcessPath`
- `src/app/MainWindow.h` / `.cpp` — `onForegroundStateChanged`, `onForegroundAltModifierReleased`, `applyProfileSwitchFromForegroundState`, `maybeResetHotkeyLatchForForeground`, `ensureForegroundReadyForFeatureHotkey`, `finishForegroundSessionGate`
- `src/app/FeatureHotkeyGate.cpp` — blocks hotkey **execution** in edit dialogs only; must not block foreground sync
- `src/core/capture/ScreenCapture.cpp` — foreground HWND hint TTL, `healLinkedTargetProcessPathFromForeground`
- `src/app/ProfileManager.cpp` — `profileIdForForegroundHwnd`

Cursor rule: `.cursor/rules/alt-tab-hotkey-foreground.mdc`. Mistake history: [§9.6](#96-regression-mistake-log-오답노트--agents-only).

---

## 9. Development Governance

### Ownership

- Codebase is **100% AI-maintained**: implement, refactor, document, changelog via AI.
- Human user directs work in **Korean chat only**; does not hand-edit unless coordinating with AI.

### Language policy

| Artifact                               | Language                          |
| -------------------------------------- | --------------------------------- |
| Code, comments, docs, rules, changelog | English                           |
| User chat replies                      | Korean                            |
| In-app UI strings                      | Korean (`tr()`, `QStringLiteral`) |
| JSON block `type` and enum strings     | English (serialization stability) |

### After every completed task

1. Append entries under `[Unreleased]` in [§11 Changelog](#11-changelog-and-version-history) (`Added` / `Changed` / `Fixed` / `Removed`) as you implement.
2. **Stability / run / foreground / hotkey tasks:** read [§8.21 Architecture stabilization roadmap](#821-architecture-stabilization-roadmap-mandatory--ai-execution) at task start; update the **Progress tracker** table when a phase advances; implement mapped **work packages** (`.cursor/rules/architecture-stabilization-roadmap.mdc`).
3. **Final user reply:** include the [§9.7 task-close summary](#97-task-close-user-summary-mandatory--agents-only) (**원인 / 해결 / 이번에 할 일 / 앞으로 할 일 / 한줄 / 로드맵**) in beginner Korean.
4. If the chat surfaced a new user preference signal, append a dated bullet under [§9.5 User preference profile](#95-user-preference-profile-cumulative--agents-only) in the **same task** (append-only; no separate files).
5. **Before closing the task:** bump version per [§10](#10-versioning-policy) — update `CMakeLists.txt`, move `[Unreleased]` into `## [x.y.z] - YYYY-MM-DD`, add Korean section to **`UpdateLog/update_log.md`** (§3.7), leave empty `[Unreleased]`. Then run **`.\scripts\build-release.ps1` only** when C++/headers/`CMakeLists.txt` changed; skip build for docs/rules-only. **Then mandatory backup + GitHub release** per [§3.6](#36-github-backup-and-release).
6. Keep diffs minimal; match existing C++ / Qt conventions.
7. For overlay/capture/modal UI work: run the [§8.5 template capture checklist](#85-template-capture-and-post-pick-ux-mandatory--manual-verify) on Windows before closing the task.
8. **Do not regress IDE build / F5 workflow** ([§3.1](#31-ide--cursor-build-workflow-mandatory--do-not-regress)): keep `.vscode/` tracked files, `cmake.enabled: false`, empty `launch.json` configurations, F5 → Build and Run task only (`.cursor/rules/f5-build-and-run.mdc`); never replace F5 with CMake Tools or CodeLLDB.

### Diff conventions

- Focused changes only; no drive-by refactors.
- Reuse existing abstractions (`ScreenCapture`, `ImageMatcher`, `BlockFactory`, etc.).
- Comments only for non-obvious logic.

### 9.5 User preference profile (cumulative — agents only)

**Status:** Added 2026-07-21. **Not** user-facing copy for `UpdateLog/update_log.md` unless a preference directly changes in-app UI.

**Purpose:** Stable record of the human director’s **work style**, **collaboration habits**, **UI/aesthetic taste**, and **technical leanings** so every new agent session starts aligned — without relying on chat history.

#### Recording policy (mandatory for every agent)

| Rule | Detail |
| ---- | ------ |
| **Where** | **This section only** in `AGENTS.md` — **no** `USER_STYLE.md`, `PREFERENCES.md`, or other files |
| **When** | Same task when the user states or clearly implies a preference, habit, aesthetic direction, or anti-preference (even in passing) |
| **How** | **Append** a dated bullet (`YYYY-MM-DD:`) under the best-matching subsection below — **never delete or rewrite** prior bullets; refine only by adding a newer dated bullet that supersedes in practice |
| **Task start** | Skim this section before implementing UI, docs, agent workflow, or architecture choices |
| **Task close** | If the chat surfaced new preference signal and it is not yet here → append before closing |
| **Changelog** | §11 may note “documented user preference in §9.5” for governance tasks; **full text lives here**, not in §11 |
| **Cursor rules** | If a preference must be always-applied (e.g. “never tell user to copy files”), add a one-line pointer in `.cursor/rules/ai-governance.mdc` or `immediate-handover.mdc` — **content stays in §9.5** |

#### Work and collaboration style

- **2026-11-09:** User's explicit conditional stop order: when live account weekly allowance is **5% remaining or less** (weekly used >=95%), stop starting product edits/builds/tests, bring in-flight writes to a safe state or record exact live process/session/log, save the current handoff plus a next-bot prompt, and pause the active goal. Check the host `get_usage_limits` at work boundaries and before substantial work; prefer `rateLimitsByLimitId` and identify the 10080-minute weekly window in primary/secondary. Remaining is `100-usedPercent`, clamped to 0–100; missing values are unknown. Thread token usage/unbounded goal budget is not account weekly quota. Next bots must read live usage before resuming and retain this rule. Do not purchase/reset allowance or claim continuous background monitoring. This dated instruction overrides the earlier standing continuation order when its threshold is verified.
- **2026-11-08:** Standing order: chain remaining authorized work, fix avoidable blockers, use useful independent parallel operations, and avoid unchanged re-verification or permission loops. UI improvements must follow observed evidence.
- **2026-11-08:** Windows inspection uses process/CIM reads, `GetWindowRect`, `CopyFromScreen`, and optional `PrintWindow`; no Computer Use, mouse/key injection, activation, movement, resizing, minimize/restore, `SetForegroundWindow`, `ShowWindow`, `SetWindowPos`, or `SendKeys` to inspect. Distinguish actual screen captures, occlusion, DPI virtualization, and an application-generated Qt render.
- **2026-07-21:** Directs work in **Korean chat only**; expects the codebase to stay **100% AI-maintained** (implement, document, changelog via agent).
- **2026-07-24:** Wants **chat replies in plain Korean, as short as possible** — no jargon, no long tables, no class/file names unless the user asks; diagnosis/log reports default to a **few bullets** (결론 → 언제 → 심각도); full technical detail stays in `AGENTS.md` / rules only.
- **2026-07-24:** On **problem reports** (bug, lag, crash, regression): agent must **investigate first**, then explain **증상 / 원인 추정 / 해결 방향 / 다음 조치** in beginner-friendly Korean **before** starting code or build fixes; always-applied `.cursor/rules/explain-before-fix.mdc`.
- **2026-07-29:** Task-close summary ends with **로드맵** — every completed task reports §8.21 progress tracker status (완료/진행/미착수 + next pick) in beginner Korean (`task-close-summary.mdc`, §9.7).
- **2026-07-29:** At **every completed task**, final reply must include a **초보자용 6줄 요약**: **원인 / 해결 / 이번에 할 일 / 앞으로 할 일 / 한줄 / 로드맵** — always-applied `.cursor/rules/task-close-summary.mdc`, AGENTS.md §9.7.
- **2026-07-29:** Task-close summary must include **앞으로 할 일** (next roadmap / follow-up), not only **이번에 할 일** (immediate user actions).
- **2026-07-29:** Structural stability work must follow the **detailed AI execution roadmap** in AGENTS.md **§8.21** (phases R0–R7, work packages, progress tracker) — not ad-hoc refactors; `.cursor/rules/architecture-stabilization-roadmap.mdc`.
- **2026-07-24:** Profile **foreground auto-switch** should feel snappy: prefer **process path** when title-only match would wrongly pick default; shorter stability/min-interval for definitive exe match (0 ms / 150 ms).
- **2026-07-25:** All PIPBONG lag/stutter diagnosis uses **one** opt-in profiler — **`AppStutterProfiler`** → `app-stutter/latest.md` (§8.14); do **not** add per-subsystem profiler classes; extend `AppStutterProfiler` event kinds or `DiagnosticHub` breadcrumbs instead.
- **2026-07-28:** **응답없음** / force-kill when crash/hang UI missing: prefer always-on **`live-session/latest.log`** (§8.18); user says 응답없음 in chat → read that log first for AI diagnosis (complements opt-in `app-stutter`).
- **2026-07-21:** Prefers the agent to **execute end-to-end** — scripts, rules, handover included — not hand the user a checklist of “copy this file / paste step 3”.
- **2026-07-21:** When asking for **prompts or policy packs** for other projects, wants **one single copy block** (통째 복붙) — not split instructions where the user must paste multiple follow-up pieces.
- **2026-07-21:** For prompt-only requests, deliver **the prompt block only** — avoid wrapping meta-explanation unless asked.
- **2026-07-21:** May **defer version bump / git push / GitHub release** until explicitly requested; do not assume every task close must ship immediately when the user has paused release cadence (default policy in §10 still applies when they ask to close a versioned task).

#### UI, visual, and aesthetic

- **2026-11-08:** Wants an Apple-inspired, refined glass appearance with gradients and ambiguous pearl/lilac/sage tones rather than a single strong theme color. Preserve compact workflows, readable text and clear selection/focus/disabled states. Inspect actual product renders and passive native captures without activating or repositioning windows.
- **2026-07-21:** Wants the app **prettier and more polished** but **without changing the stack** — stay on **Qt6 + C++ + Win32**; no Electron/Flutter migration for looks alone.
- **2026-07-21:** Favors **compact, scannable** workflow UI — short column headers and list labels (**시간**, **매칭**, **종류**), breadcrumb/status chips, less redundant Korean wording in dense tables.
- **2026-07-21:** Prefers **subtle** in-game/target-window feedback (soft ROI outline, restrained glass pulses) over loud/neon chrome unless the feature is explicitly “look at me” (e.g. trigger watch may use distinct but **refined** accent families, not harsh cyan/neon).
- **2026-07-21:** Pulse/blink animations (e.g. trigger **쿨다운**) must stay **readable on dark theme** — text and row chrome must not fade to near-black or match the background at the pulse minimum.
- **2026-07-21:** Likes **terminal- / tool-style** density where appropriate (stat chips, log panel aesthetic) alongside readable Korean `tr()` strings.

#### Technical and architecture preferences

- **2026-07-21:** **Incremental builds only** — strong intolerance for full `cmake --preset` / vcpkg reinstall loops; agent must use `build-release.ps1` and documented IDE path (§3.1–§3.2).
- **2026-07-21:** **Single master handover doc** — `AGENTS.md` only (plus high-level `README.md`); policies and ops procedures must be **in the same task**, not “document later”.
- **2026-07-21:** Policy transplant to other repos should remain **self-contained** (scripts + `.cursor/rules` + `AGENTS.md` sections) so another agent can adopt behavior without PIPBONG chat context.
- **2026-07-21:** Prefer **minimal diffs** and existing abstractions; avoid drive-by refactors and new one-off patterns when a shared widget/policy already exists.

#### Anti-preferences (explicit don’ts)

- **2026-07-21:** Do **not** create separate preference/style memo files outside `AGENTS.md`.
- **2026-07-21:** Do **not** tell the user to manually copy policy fragments the agent could write to the repo.
- **2026-07-21:** Do **not** “fix” slow IDE by re-enabling CMake Tools configure-on-open or CodeLLDB as daily F5.
- **2026-07-21:** Do **not** replace verified Win32 overlay / input / keyboard patterns with Qt shortcuts without explicit request and regression plan.
- **2026-07-24:** After a hard bug is fixed, wants **지침 + 정책 + 오답노트** written in-repo in the **same task** — how it was solved, which code, and which wrong paths were tried — so the next agent does not repeat failed fixes ([§8.15](#815-alt-tab-foreground-sync-and-feature-hotkey-latch-mandatory--do-not-regress), [§9.6](#96-regression-mistake-log-오답노트--agents-only)).

- **2026-11-09:** When work has run for many hours, stop expanding the improvement backlog, give bounded remaining delivery gates/ETA and finish the current changes. Separate confirmed bugs from refactoring, hypothetical edge-case checks and repeated required verification; elapsed time alone is not a code-quality verdict. User requested one Bugbot-style code review plus evidence-based optimization before delivery.

### 9.7 Task close user summary (mandatory — agents only)

**Status:** Added 2026-07-29. **Not** a substitute for `explain-before-fix` on bug reports (that runs **before** fixes); this runs **after** the task is complete.

**Purpose:** Every completed user task ends with a **short beginner-level Korean recap** so the director knows what happened and what to do next — without reading `AGENTS.md` or chat technical detail.

#### Agent rule (mandatory)

| When | Action |
| ---- | ------ |
| **Task close** | Final reply includes **원인 / 해결 / 이번에 할 일 / 앞으로 할 일 / 한줄 / 로드맵** (see table below) |
| **Mid-task** | Not required unless user asks for summary |
| **Docs/policy-only task** | Still send the block; **이번에 할 일** / **앞으로 할 일** may be “없음” or “Reload Window” if rules changed |

| Label | Content |
| ----- | ------- |
| **원인** | What was wrong or what was requested — one plain sentence |
| **해결** | What we did or decided — one or two short sentences (outcome, not file names) |
| **이번에 할 일** | User actions **now** — **1–3 bullets max** (e.g. F5, repro once, toggle a setting) |
| **앞으로 할 일** | **Next** steps — **1–3 bullets max** (roadmap phase, open manual verify, “다음에 … 해줘” hint). “없음” when nothing pending. |
| **한줄** | One-line wrap-up |
| **로드맵** | **Last line always.** Snapshot of §8.21 **Progress tracker** (R0–R7): what is done / in progress / not started, and the next phase the agent would work on — **1–2 short Korean sentences**, beginner-friendly phase names (no file paths). Read the table in AGENTS at close; update the table in the **same task** if this task advanced a phase. |

**Language:** Korean, everyday words — same bar as [§9.5](#95-user-preference-profile-cumulative--agents-only) brief replies. No class names, paths, or jargon unless the user asked for technical depth.

**Cursor rule:** `.cursor/rules/task-close-summary.mdc` (always applied). Cross-ref: `.cursor/rules/brief-korean-replies.mdc`, `.cursor/rules/explain-before-fix.mdc`.

### 9.6 Regression mistake log (오답노트 — agents only)

- **2026-11-09 (local):** A profile directory archive is not self-contained when projectDirectory points elsewhere or ImageFind templates are absolute. Baseline83968 reproduced wrong/missing external templates after source deletion, including a same-name canonical collision. Copy referenced assets/sidecars into owned staging and rewrite only its JSON; fail missing assets without replacing the previous package. Import staging already rebases JSON to a future directory: explicitly use the actual staged asset root and refuse archive references that escape it. Do not repair export by mutating the user document or by accepting missing assets as success.

- **2026-11-09 (local):** Freeze a history command reason before any prepare/path callback; otherwise a feature-only checkpoint can become a full workspace undo and overwrite unrelated library changes (baseline8690/UI74). Pin the controller for an in-flight command and retire shared host state before owner teardown. Check retirement before file work/publication; an already-running restore must finish or roll back its file transaction and keep a committed true result while skipping dead UI callbacks. QDialog parent ownership and unique ownership cannot both delete a progress dialog; use a guarded pointer and explicit teardown. A package pause acquired inside a nested wait is released only after acquisition returns, preserving other borrowers. Deferred completion/error publication must carry action lifetime/epoch and block reentry.

- **2026-11-09 (local):** A frozen ROI rectangle is only valid for the binding that produced it. Pass the retained pending ExecutionContext into frame queries, initialize a new context from the session-selected title/process before lookup, and revalidate that binding before staging/confirmation. Frame callbacks may replace the context or destroy the controller. Cancel only the still-owned pending session; leave replacement contexts intact. Matching title/process normalization is shared core capture code rather than a UI-layer dependency.

- **2026-11-09 (local):** Baseline7641 returned73: a real unrelated editor destructor closed the recorded current preview indirectly through ScreenRegionOverlay::dismissAll. A global ROI overlay is not owned by whichever editor happens to close last. Keep separate caller leases plus per-show generations; constrain close/query/selection to the lease, guard all edit/toolbar callbacks by the presentation generation, and allow a replaced request to receive its hidden notification without clearing the replacement. A query or backend callback can reenter: freeze caller values and recheck generation before hiding or publishing. First-ROI controllers sharing the same QWidget need separate leases. Recorded native-window ports and offscreen real editor/controller teardown establish these contracts; they do not prove native HWND placement/drag/focus or global capture-target correctness.

- **2026-11-09 (local):** A fixed-point update plus global refcount cannot identify whose lock it updates. Baseline26535 reproduced an older context's match moving a newer owner's point. Carry controller/context/profile/feature/binding/run identity into claim arbitration, keep owner priority stable across updates and early/feature transitions, and restore the previous eligible owner when the winner retires. Compute anchors from that context instead of global capture state. Batch plans before backend callbacks so registry/controller destruction cannot leave raw session writes pending. Prepare bindings before first capture; suppress ROI/preempt/pause/stopped claims and retain external-clip restoration only in the single native backend. Recorded ports establish ownership policy, not actual OS clip/hook/input behavior.

- **2026-11-09 (local):** Never retain a feature row index across a stop callback: even a live unchanged Project can lose an earlier row. Hold a model lease, freeze the selected feature value, revalidate owner/root/replacement generation, then resolve its ID again. Inactive targets also need known-owner and persisted-byte checks after callbacks. Copy input QString values before callbacks can destroy their source object. Publish caller-owned output IDs and invalidate caches before callbacks that can destroy those objects; after a commit, return its true outcome while guarding remaining publication through a shared retirement state. Stop callbacks must carry the owning profile as well as feature ID.

- **2026-11-09 (local):** A profile-generation check after modal exec does not protect a destroyed parent or a library changed during confirmation. Own modal objects by heap/QPointer, freeze a source ticket and block nested commands while gated. Release the gate before checkpoint/mutation. Since history checkpoint pumps events, revalidate caller/source/library immediately afterward; save also rechecks feature content when generation did not change. Mutation-attempt revisions must advance even for failed I/O that may have partially changed files. A failed preview can publish status that selects another entry; retain an epoch and do not overwrite the newer preview. Never move a unique_ptr in one function argument while testing it in another argument: evaluation order can clear the matching preview ID.

- **2026-11-09 (local):** A target detail read can call synchronization, metadata persistence and editor/list callbacks before returning. A caller-only QPointer check cannot protect a controller member that was destroyed inside those callbacks. Freeze callbacks/read ports, guard controller lifetime and logical source after callbacks, and avoid later member/cache writes after retirement. Own successful process-path healing is an expected source change; advance its expected path without accepting an unrelated profile/revision change. Timed presentation must also discard stale results, coalesce nested refresh, stop after successful shutdown and name the real button labels in empty-state help.

- **2026-11-09 (local):** A basic imported model/name check does not prove package portability. Delete the original source and resolve a packaged Korean PNG through the real ExecutionContext. Rebase imported/recovered roots before publishing registration, stage validation off GUI, retain old selection on manifest failure and preserve newer local files during recovery. Windows bsdtar listing uses the system code page even for UTF-8 ZIP names; decode its output accordingly. Worker results need lifetime/source checks and failure/null completion must release busy state; staging cleanup must remain off GUI even when the final shared reference is released there.

- **2026-11-09 (local):** Save As path success alone is insufficient when profile reload and package sealing use a separate canonical JSON. Require both snapshots, keep the original document path/dirty model on canonical failure and report any already-written external copy honestly. A clean external source may be read-only: checkpoint its pending canonical snapshot without rewriting that source. Mirror writes are individually atomic, not a journaled multi-file transaction. File/modal commands also need frozen source tickets and a busy guard; settings/memo failure must block import before its selection-changing commit, and export must honor seal failure. Test actual files/reload/package bytes separately from recorded dialogs.

- **2026-11-09 (local):** Owner tags alone do not isolate native feedback if the overlay still reads the global capture target. Route an owned context and physical client frame, with per-context/frame layer identity, and keep old owner leases until their layers retire. Client points use client origin rather than DWM frame origin. Worker capture must not synchronously wait forever for GUI hide while GUI teardown waits on the worker. Register a capture lease under the publication mutex, release that mutex before a bounded native hide, suppress later publication through the pixel copy and reject capture if hiding fails. Never hold the mutex across a worker→GUI message. Recorded ports establish policy/lifetime only, not actual overlay placement or an original-hang diagnosis.

- **2026-11-09 (local):** An editor can still reference a library preview after its host resets the preview. Never recover the previous feedback key by dereferencing that retired feature; cache its ID, detach before cleanup, and retain the displayed model through rebinding. Project replacement also needs a model lease. Feature ID alone is not an execution-feedback key: isolate profile/document/library scopes and require both session owner and actual displayed model before live publication. Preserve completed feedback in its own scope rather than clearing it for an unrelated background collision. Qt setter callbacks can synchronously rebind the editor, so use a binding epoch and reacquire source/session identity after mutating callbacks.

- **2026-11-09 (local):** Workflow edits must match the active owner, not only feature ID: a background session can share the active document's ID. Resolve batch options/mouse-lock eligibility through featureForSession. Defer flags must be set before publishing status because title/UI callbacks can erase or replace the session. Repeat channels also need profile/context identity; retirement only when begin is called misses replacements that never call begin. UI timing/log callbacks can replace sessions or delete the publisher, so snapshot values first and reacquire before later log/batch/flushAll work. Keep real Wait/async/controller and actual shell regressions; recorded gates/options are not proof of native lock/target/input behavior.


- **2026-11-09 (local):** Returning AwaitingRoiEdit from the initial lifecycle call alone does not prevent other launch paths. TriggerMonitorController.ensure scans idle Monitoring sessions independently, and scoped-target resume can also relaunch waiting sessions. Carry an explicit awaitingFirstTemplateRoi session gate through the central launch policy and all automatic/engine/Hold entry points; clear it only for confirmed launch, valid fallback or owned cancellation. A real prepared trigger session with recorded monitor/resume ports must show zero launches before confirmation and positive controls after it. Keep the native preview/input limitation separate from this scheduling proof.


- **2026-11-09 (local):** First-start ROI callbacks previously captured a raw ImageFindBlock while the overlay queues edits on qApp; project/workflow replacement can destroy that block before delivery. Confirmation and cancellation by active feature ID can hit a replacement owner. Keep weak controller/context and frozen document/profile/generation/engine/block JSON guards, reacquire before dereferencing, stage edits until confirmation and cancel only the matching waiting session. Filtering invalid ROI entries must preserve original indices. Snapshot the physical coordinate frame rather than converting against a later shared capture target. Dismissal/publication can synchronously replace the preview; distinguish pending/confirming/settled states and revalidate after each callback. Recorded tests do not prove native overlay/window identity or game input.


- **2026-11-09 (local):** In window-shell fixtures, recursive QWidget `close()` can short-circuit before `closeEvent`; verify the controller reentry guard by entering `handleClose` within the checkpoint. Shutdown processes queued events before displaying a failure warning, so a zero-delay one-shot acknowledgment can fire too early and leave the offscreen fixture modal. Own test PID48428 was interrupted and build83458 ended exit1; use a repeating acknowledgment tied to the actual warning. This was a fixture issue, not evidence of another native product hang. Prove explicit exit with a bounded separate QApplication event loop: a bool quit policy alone cannot establish process termination.


- **2026-11-09 (local):** Source review of close-to-tray found that `requestApplicationQuit` left `m_forceQuit` set after a failed save, while explicit close did not restore the application quit-on-last-window policy. Update-ready also hid the tray before checking save success. Keep quit intent scoped to the request; retain restore UI on checkpoint failure and commit exit policy/tray hiding only after success. The window-shell fixture uses real offscreen close events and a real locked canonical project, while recording OS tray/topmost/presentation ports. Do not infer native tray notification, Z-order or geometry delivery from those tests. Title publication can delete its controller via `windowTitleChanged`; weak lifetime guards must survive that callback before touching the status timer/title bar.


- **2026-11-09 (local):** Auxiliary extraction must preserve fixture visibility as well as production behavior. Replacing WorkspaceHistory's hidden memo construction with the user-facing toggle persisted an open memo; its focused editor later blocked the second hotkey in an unrelated real Wait fixture (exit55). Keep hidden fixture construction hidden and clear inherited memo-open values only inside isolated offscreen test setup. Do not weaken the production text-input gate. A local `ProfileManager` also requires the complete `Project` definition at destruction; include `model/Project.h` in that fixture (initial compile C2338). Accepted closes queue QObject deletion: retire only the matching active dialog at `finished`, and never let a retired instance's destroyed callback clear its replacement. Keep blocked-close and immediate-reopen cases in the canonical regression.


- **2026-11-09 (local):** A native capture made the rightmost block-add control appear close to the image edge. Do not change layout based on that impression alone. Default offscreen bounds showed eight contained controls, then a matching PID/timestamp native widget snapshot at DPR1.25 confirmed all minimum widths and bounds; the loop button right edge1260 is inside logical window1280. Physical1600×1025 agrees with logical1280×820 at1.25. This is scoped negative evidence, not proof about every possible width/DPI; no native window was moved/resized to obtain it. Future clipping reports should compare actual pixel render, Qt logical bounds and DPR before changing wrapping or minimum sizes. Compiler parallelism tests additionally preserve user flags and do not add a second MSBuild parallelism multiplier; a late process sample does not establish observed parallel worker count or speedup.

- **2026-11-09 (local):** Workflow presentation must use the current engine's session, not a feature ID or unknown-source global-log fallback. A prepared workflow from a different context must not replace the current session workflow; feedback/log callbacks can retire a session, so revalidate context/profile/source before subsequent view writes. Keep queued connections on MainWindow when existing boundary fixtures target its MetaCall queue; moving the receiver without adapting that fixture could make a stale-event test pass without delivering anything. The first new fixture had an invalid mixed-type `auto` declaration; its next failure incorrectly assumed return-to-previous changed the active row. The actual contract is a dual-row flash while execution state stays on the failed row. Use that contract, a valid owned sample PNG and a predicate waiting for the real 50-ms log flush instead of a shorter fixed sleep. Final `workflow-events-final-build.log` covers actual queued signals, callback replacement/lifetime and unchanged project bytes; native feedback anchoring remains separate.

- **2026-11-09 (local, preemption follow-up):** Preserving pause across worker restarts also requires trigger-action takeover: remove older incoming trigger leases before the new action preempts peers, or real actor contexts can wait on each other's pauses. Conditional release preserves later manual intent; nested real-context fixtures cover this dependency reversal. Intermediate `trigger-preemption-final-build.log` passed Hold checks but failed an invalid fixture assertion that an inert context with no worker must have shouldStop after shell destruction. The fixture now starts a real Wait engine before deleting the shell without prepare; `trigger-preemption-owned-build.log` is the final validation. Do not weaken worker cleanup or conflate that fixture mismatch with the independently fixed ownership/restart defects.

- **2026-11-09 (local):** Trigger preemption baseline UI57 proved two defects: resuming by feature ID unpaused a replacement context's user pause; an overlapping trigger saw the first pause and did not acquire ownership, so the first completion resumed shared peers early. Use weak context/profile identity and counted claims, with a single atomic flag+intent-generation lease so same-value manual pause/toggle cannot be overwritten. Resume nested cursor frames before waking peers; defer out-of-order frames. Releasing registry entries must release claims, and a cleanup-owning controller must be declared after the registry it references. Static follow-up found worker restart cleared pause and Hold tap scheduling ignored pause; production continuation now preserves pause and the real recorded-emitter fixture verifies paused start, peer-lane progress and release while paused. Prevent all-paused polling from spinning on `!lanes.empty()`. These tests do not prove native hook/game delivery or other ExecutionContext fields thread-safe.

- **2026-11-09 (local):** Trigger watch restore/prune must bind to a frozen workspace and owning profile: a feature ID may belong to a live session from another profile, so deleting/disabling the active document's same ID must not stop that foreign session. Restoration callbacks can replace the project or change the persisted armed list; abort the older snapshot before another start/write, preserve prior suppression and allow retry after a real settings lock. Serializing restoration must not silently drop idle-monitor ensure requests raised during preparation: defer one ensure until suppression unwinds rather than spinning a zero timer while busy. Recorded callback/owner fixtures, actual validated workspace replacement and real file-lock/retry plus Wait-engine supervision cover these paths; actual ImageFind/native hooks/input remain unverified.

- **2026-11-09 (local):** Hotkey extraction exposed a raw-feature lifetime gap: foreground preparation/switch reconciliation may replace the active document before the caller next dereferences its feature. Looking up the same ID in the replacement document is insufficient because another profile may reuse it. Freeze project/owner/generation, reject replacement, and only reacquire within the unchanged document. Pending Hold starts retain the same token and release cancels it; cleanup callbacks must not finish a replacement session/context. An actual offscreen workspace install inside real lifecycle foreground preparation, plus recorded-port generation/context replacement, passed. Keep the original editor/unavailable/default-profile fast paths: the integration fixture counts foreground-gate calls and requires zero in those cases. Native hook queued edges across registration changes remain separately unverified.

- **2026-11-09 (local):** The storage-edge baseline failed all five cases: legacy reorder/default writes left changed memory after a locked manifest, duplicate order IDs were accepted, committed removal cleanup deleted recovery.json before locked workspace data, and registered missing recovery data silently became an empty workspace. Restore reordered memory on save failure, reject duplicate IDs, and route default promotion through the metadata transaction. Removal cleanup must delete staged data first and the journal last; persist original-existence flags and block missing required data before materialization. A committed cleanup lock retains its journal and warns without blocking usable profiles. Actual file locks, unlocked successful retry/reopen, retained-journal startup/retry and byte-preserved missing-data fixtures passed. This does not establish power-loss durability or external-writer synchronization.

**Status:** Added 2026-07-24. **Not** user-facing (`UpdateLog/update_log.md` gets outcome bullets only at version bump).

**Purpose:** Record **symptom → wrong fix → correct fix** for regressions that took multiple agent iterations, so future work does not repeat discredited approaches. Full mandatory patterns live in **§8.x**; this section is the **historical wrong-answer notebook**.

- **2026-11-08 (local):** A passive portable inspection (PID 138952, `work/portable-214401`) recorded a 2,181-ms GUI heartbeat gap at 21:44:40 and later `aboutToQuit` at 21:45:04. The user saw the detached hang report after the initial screen/startup had looked healthy. Startup response plus a clean shutdown is insufficient to claim an incident-free smoke test. The underlying transient stall is not diagnosed by this stack snapshot; do not label it a proven false positive or blame the theme/capture without evidence. Keep the watchdog enabled, save reports quietly only when an inspection flag AND isolated DATA_DIR are present, and fail ordinary smoke validation if any incident exists by process exit. Complete hang artifacts before presentation and avoid a duplicate blocking notification after launching the report viewer. Run build-path probes only after deployment/packaging is terminal: deploy intentionally stops that exact build executable, so running a probe beside deploy invalidates the probe (observed exit -1).
- **2026-11-08 (local):** Session interruption must resolve the owning feature/profile and retain queued context/registration identity; an active document with the same feature ID is not the owner. Mouse-lock reconciliation must clear early-lock claims after the backend's `releaseAll` before reacquiring, and its position timer is needed only for a target-anchored lock. Preserve scripted-port tests and avoid testing native clipping or hooks on the user's desktop.
- **2026-11-09 (local):** Native WM_NCHITTEST screen pixels and Qt widget coordinates must not be mixed. Convert screen→client in the native window, then divide the local offset by that window DPR; preserve fractions and avoid scaling the global desktop origin. Also, diagnostic callbacks need owned registration epochs, GUI-only execution and stale-publication guards. Never call or destroy an arbitrary callback while holding the registry mutex. A watchdog must copy immutable text rather than traverse GUI objects or mutable worker workflow blocks.
- **2026-11-09 (local):** A settings integration fixture left autoSelectRunningFeature=false in the shared UI-test profile. The next package POST_BUILD UI run returned30 at the unchanged300-loop label assertion because that fixture assumed the running feature would be selected automatically. Restore both global keys and original profile-settings bytes after the fixture window is destroyed; make display tests select their feature explicitly without changing product policy or relaxing the loop count/deadline. Retain the failed package log and require a subsequent canonical build/package pass to prove repeat-run isolation.
- **2026-11-09 (local):** Do not launch a successor after one checkpoint and then call a second fallible prepare/save; a late save failure can leave two instances. Keep the shutdown busy gate held across one successful persistence sequence, launch and finalization. Test each save and launcher failure before finalization, nested attempts and deletion from callbacks. Settings acceptance already writes cached values: report persistence failure and forbid restart without pretending runtime or all stores were rolled back. Guard modal source before setters, and keep native UAC/registry delivery distinct from recorded-port coverage.
- **2026-11-09 (local):** A feature ID identifies a registry slot, not a particular Hold lane. Worker ready jobs, queued completion, coalesced UI/end and final UI flush can outlive that slot. Validate immutable context/profile/generation/lane ownership before mutation and again after side effects. A stop must target the old token; old post-tap cleanup must never remove a new lane. Preserve the original hold reader through foreground deferral and continuation. Cover both an in-flight replacement and a completion queued before a same-ID restart with recorded emitters; do not substitute timing-only assertions or native-input claims.
- **2026-11-08 (local):** The forced offscreen 3.5-second stall with profiling enabled exposed a separate diagnostic failure: probe PID 143300 wrote a hang artifact, then exited with `0xe06d7363` on recovery. `noteGuiPulse` held `g_mutex` while `recordGuiStallLocked` called `writeReportFiles`, whose `buildMarkdownReport` tried to lock the same non-recursive mutex. Counter mutation must finish and unlock before report construction/file I/O. Report replacement now uses QSaveFile so watchdog/recovery/shutdown writers cannot interleave partial output. Keep the actual watchdog-plus-critical-profiler probe, including successful process exit and a persisted critical-stall counter, rather than weakening its assertions or disabling the watchdog/profiler. This is distinct from the earlier passive-run stall, where profiling was disabled and the root cause remains unproven.
#### Recording policy

| Rule | Detail |
| ---- | ------ |
| **Where** | **This section only** — no separate `MISTAKES.md` |
| **When** | Same task as the verified fix, when user confirms resolution or agent closes a multi-attempt bug |
| **How** | One dated entry: symptom, misdiagnosis, failed patches (version refs), root cause, shipped fix (version + symbols), link to §8.x |
| **Cursor rules** | Always-applied `.cursor/rules/*.mdc` for patterns agents must not regress; §9.6 holds **why earlier attempts failed** |

#### Alt+Tab back → feature hotkeys dead until PIPBONG focused once

**Date:** 2026-07-24 · **Verified:** v0.8.294 (user confirmed) · **Pattern:** [§8.15](#815-alt-tab-foreground-sync-and-feature-hotkey-latch-mandatory--do-not-regress)

| | |
| - | - |
| **Symptom** | Main target focused → hotkeys OK → Alt+Tab away/back → hotkeys dead → focus PIPBONG once → OK again |
| **Misdiagnosis** | Stale `ScreenCapture` HWND / wrong profile after foreground change; “foreground gate” ordering only; “user must click PIPBONG to resync” |
| **Failed approaches (do not retry as sole fix)** | **v0.8.289–0.8.291:** profile/capture bind order, `adoptForegroundLinkedCaptureIfMatched`, gate ordering — improved runs but **did not** fix Alt+Tab hotkey death. **v0.8.292:** `runForegroundGateActive` / `linkedCaptureBlockedByForeground` tweaks — same. **v0.8.293:** WinEvent `QMetaObject::invokeMethod`, process-path profile match, remove `FeatureHotkeyGate` from foreground sync — **necessary** but user still saw dead hotkeys until **v0.8.294**. |
| **Root cause** | (1) Foreground sync not reliably on UI thread / empty title. (2) **`HotkeyManager` hook latch** stuck: toggle `armed=false` or mouse `buttonDown=true` when KEYUP/button-UP lost during Alt+Tab shell transit — hook swallows next KEYDOWN without firing feature. |
| **Shipped fix** | **v0.8.293:** `onForegroundWindowChanged`, `profileIdForForegroundHwnd`, `healLinkedTargetProcessPathFromForeground`, `finishForegroundSessionGate`. **v0.8.294:** `HotkeyManager::resetHookLatchState()`; Alt-release edge + `maybeResetHotkeyLatchForForeground` (once per linked HWND); `ensureForegroundReadyForFeatureHotkey()` in `onHotkeyTriggered` / `onHotkeyHoldStarted`. |
| **Key symbols** | `resetHookLatchState`, `onForegroundWindowChanged`, `maybeResetHotkeyLatchForForeground`, `m_lastHotkeyLatchResetForegroundHwnd`, `m_altTabModifierWasHeld`, `ensureForegroundReadyForFeatureHotkey`, `finishForegroundSessionGate` |

#### Feature groups — duplicate headers / assign appears to fail during runs

**Date:** 2026-07-28 · **Shipped:** v0.8.359 · **Pattern:** [§8.19](#819-feature-list-groups-mandatory--do-not-regress)

| | |
| - | - |
| **Symptom** | Group assign/drop looks broken; same group header twice; members outside header; hold/hotkeys flaky after group UI edits |
| **Misdiagnosis** | More consolidate on refresh; merge groups by duplicate name; skip all consolidate while any session exists |
| **Failed approaches (do not retry)** | **v0.8.354–0.8.356:** `repairFeatureGroupLayout` + `mergeDuplicateFeatureGroupsByName` on every `refresh()`; skip `consolidateAll` when any run highlight — members stay non-contiguous → duplicate headers |
| **Root cause** | `groupId` set without `moveFeatures`; repair deferred when runs active left scattered members; name-merge destroyed user intent |
| **Shipped fix** | **v0.8.359:** `FeatureGroupMutation` (assign moves + consolidate); `FeatureListViewModel`; load-only `repairOnLoad`; `FeatureGroupLayoutSim`; consolidate skips only active **workflow burst** feature ids |
| **Key symbols** | `FeatureGroupMutation::assignToGroup`, `FeatureListViewModel::buildRows`, `groupMutationSkipFeatureIds`, `repairOnLoad` |

#### Startup white screen / exit after v0.8.359 groups

**Date:** 2026-07-29 · **Shipped:** v0.8.360 · **Pattern:** [§8.19](#819-feature-list-groups-mandatory--do-not-regress)

| | |
| - | - |
| **Symptom** | F5/start → **응답 없음** → white main window → process exits; `live-session/latest.log` has session header only |
| **Misdiagnosis** | Hang watchdog / crash report dialog alone; stale build without recompile |
| **Failed approaches (do not retry)** | Assume log will show GUI_HANG without fixing list build path |
| **Root cause** | `buildRows` used `project.features()[i-1]->groupId()` without null guard — access violation when a prior feature slot is null |
| **Shipped fix** | **v0.8.360:** `featureAt(i-1)` null check; `setActiveProfileId` refreshes list after collapsed-group settings load |
| **Key symbols** | `FeatureListViewModel::buildRows`, `FeatureListPanel::setActiveProfileId` |

#### Hold mode stops mid-press (one tap / loop then dead) — reconcile on poll

**Date:** 2026-07-29 · **Verified:** v0.8.362 (user confirmed) · **Pattern:** [§8.20](#820-hold-mode-latch-and-run-continuation-mandatory--do-not-regress)

| | |
| - | - |
| **Symptom** | **홀드** does not repeat while key held; Q/W/E/R together misbehaves; log shows rapid `hold start` / `hold tap` / `hold end`; same-key hotkey + KeyPress Tap especially bad |
| **Misdiagnosis** | Stale sessions only (`holdSessionBlocksNewPhysicalStart`); foreground gate; feature **그룹** refresh killing runs; “user must focus PIPBONG” |
| **Failed approaches (do not retry as sole fix)** | **v0.8.357–0.8.358:** stale session teardown on hold start. **v0.8.355:** group `refresh()` / `projectModified` churn. More `reconcileHoldBindingDown` on UI reconcile without separating poll vs latch heal. Trust only `GetAsyncKeyState` without hook latch during tap pulses (reverts v0.8.373 latch-only continuation). |
| **Root cause** | Loop/tap **continuation polls** called `reconcileHoldBindingDown`, which on one `GetAsyncKeyState` miss while hook `keyDown` still true **immediately emitted `hotkeyHoldEnded`** — session `holdRunActive` cleared mid-hold. |
| **Shipped fix** | **v0.8.362:** `isHoldBindingStillActiveForRun` for all continuation polls; `reconcileHoldBindingDown` defers end via existing deferred KEYUP recheck instead of immediate emit. |
| **Key symbols** | `isHoldBindingStillActiveForRun`, `reconcileHoldBindingDown`, `shouldContinueRunSession`, `launchHoldKeyTapRun`, `reconcileHoldLatchForActiveHoldSessions`, `scheduleDeferredKeyboardHoldEnd` |

---

## 10. Versioning Policy

**Single source of truth:** `project(PIPBONG VERSION x.y.z)` in `CMakeLists.txt` → `configure_file` → `build/generated/PipbongVersion.h` → `Application::setApplicationVersion()`.

**Do not** hardcode version strings elsewhere.

### Mandatory bump every completed user task

When the user’s request is **done** (code merged, changelog written, version bumped):

| Step | Action                                                                                                                                                                                                        |
| ---- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1    | Increment version in `CMakeLists.txt` (see table below)                                                                                                                                                       |
| 2    | Move all `[Unreleased]` bullets into `## [x.y.z] - YYYY-MM-DD` in [§11](#11-changelog-and-version-history)                                                                                                    |
| 3    | Add matching Korean section to **`UpdateLog/update_log.md`** ([§3.7](#37-user-facing-korean-update-log))                                                                                                      |
| 4    | Leave empty `[Unreleased]` (`### Added` / `Changed` / `Fixed` / `Removed` headers only, or blank)                                                                                                             |
| 5    | Update **Current version** at the top of this file                                                                                                                                                            |
| 6    | **Incremental build at task close** when compile inputs changed — **`.\scripts\build-release.ps1` only** (never `cmake --preset` if `build/CMakeCache.txt` exists). Skip docs/rules-only. |
| 7    | **Backup:** `git add` / `git commit` / `git push origin main` on **`Baegovda/PIPBONG`** ([§3.6](#36-github-backup-and-release))                                                                               |
| 8    | **Release:** `.\scripts\create-github-release.ps1` (package + publish `vX.Y.Z` ZIP) — **mandatory on every version bump**                                                                                     |

**Do not** accumulate many tasks under `[Unreleased]` without bumping. **Do not** finish a chat task with changelog entries still unreleased and the same version number. **Do not** bump version without push + GitHub Release in the same task.

### Which segment to increment

| Bump                      | When                                                                                                    |
| ------------------------- | ------------------------------------------------------------------------------------------------------- |
| **Patch** `0.3.0 → 0.3.1` | **Default — every completed user task** (bugfixes, UX, docs, small features, rule updates)              |
| **Minor** `0.3.x → 0.4.0` | New block type, major subsystem, or many related features in one milestone the user treats as a release |
| **Major** `1.0.0`         | Breaking JSON/project format or stable release milestone                                                |

When in doubt, **patch bump**.

### When bumping (checklist)

1. Update `project(PIPBONG VERSION ...)` in `CMakeLists.txt`.
2. Move `[Unreleased]` items into `## [x.y.z] - YYYY-MM-DD` in [§11](#11-changelog-and-version-history).
3. Add Korean section to **`UpdateLog/update_log.md`** ([§3.7](#37-user-facing-korean-update-log)).
4. Leave empty `[Unreleased]` section.
5. **Incremental build at task close** when C++/headers/`CMakeLists.txt` changed: `.\scripts\build-release.ps1` only. Skip docs/rules-only.
6. **Backup + release** (mandatory): `git commit` / `git push origin main`, then `scripts/create-github-release.ps1` ([§3.6](#36-github-backup-and-release)).

### Changelog format

Follow [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Use English; be specific (file/behavior). **All changelog entries live in §11 of this file only.**

---

## 11. Changelog and Version History

Format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/). Versioning follows [§10](#10-versioning-policy).

**User-facing Korean log:** [`UpdateLog/update_log.md`](../UpdateLog/update_log.md) — maintained on every version bump per [§3.7](#37-user-facing-korean-update-log). English §11 below is the developer source of truth.

## [Unreleased]

### Added

- Rust workspace (`Cargo.toml`, `crates/pipbong-policy`, `crates/pipbong-model`) ports `SessionRunPolicy` (including the exhaustive/fuzz invariants and libstdc++ `mt19937` fuzz stream) and `FeatureGroupMutation` / feature moves. `cargo test` is the parity check. The Windows app is still the C++ build; this is not a product cutover. The foreground run gate now uses the same Windows decision: a linked process or the longer title separates main and sub, a default profile does not match a window binding, and a background trigger still refuses the default profile. A foreground profile is chosen by the visible window root, then the process path, then a title that is not already owned by another profile. An empty stored path can be filled from that window, and this app or the shell stays on the default profile. An automatic change waits until that window stays still for 320 ms and at least 200 ms have passed since the previous automatic change. Trigger monitoring, a held modifier, and a list drag only remember the profile. This app and the task switcher do not switch; the desktop itself still resolves to the default profile. A held hotkey stays active while the hook still remembers the press. One missed physical reading starts eight 32 ms rechecks instead of ending the hold, and asking whether the run should continue never ends it. The same enabled hotkeys are not registered again. A hold key is watched for press and release, every other keyboard key toggles, and a mouse button stays on the mouse hook. A physical key or mouse button pauses or stops a run only on a rising edge, and the same run ignores another for 300 ms. A hold run ignores keys. Replacing the run drops an interruption that was already waiting.
- `pipbong-model` now loads and saves project/feature JSON with the C++ omission rules: workflow blocks (`Wait`, `Text`, `KeyPress`, `Click`, `ImageFind`), loop regions, hotkeys, trigger-list animations, and pointer feedback. Legacy `Toggle` and `Comment` load as `RepeatCount` and `Text`. ROI pixel migration takes an explicit target frame and stays empty when no frame is supplied. `repair_on_load` still runs after features are read.
- `pipbong-engine` runs a loaded workflow with the C++ control flow: nesting depth 8, loop-region exit checks, ImageFind retry-then-return, trigger-monitor single block, and recorded key/click/text commands. Wait and text execute through a platform clock and UTF-16 units. ImageFind stays on `Platform::find` unless the platform supplies template and haystack pixels. A finished region still leaves the top-level message as `정상 완료`. A key block presses Ctrl, then Alt, then Shift before the main key. A main tap releases only modifiers this block pressed, in reverse. A modifier that is already down is left alone, and tapping that same modifier as the main key records no edges. Modifier-only success text omits the main-key verb. A click presses Ctrl, then Alt, then Shift only when that modifier is up, and a tap releases them in reverse. A click that holds the button leaves those modifiers down for the next block. A tap repeats only the button; Down and Up send it once. A wheel repeats its count even when the action is hold or release. The gap between repeats is not a workflow wait. Holding a mouse button records that button until a tracked release. A tap does not leave it held, but the button stays marked as injected until the mouse session ends. Wheel buttons are not recorded. Releasing a started session sends one untracked up per held button and per held key, except a modifier that was already down when the session started. A second start keeps the first snapshot. Ending a session that never started clears the holds without sending ups. A tracked press or release keeps the key marked as injected and ignores it as user input for 300 ms after it is no longer held. An untracked pulse does not extend that window. The host advances the clock. A hold release uses the hotkey and window copied at the start. A mouse button is sent to that window only when this run injected it and the found window still matches. A keyboard hotkey is a global cleanup. A second release does nothing. Posting that mouse-up checks the process before and after the cursor point, clears only that button's key-state bit, and keeps a side button's identity in the high word. A failed check or post records one untracked button-up instead. A keyboard hotkey records one untracked key-up, and a modifier the user is still holding is left down. Entering pause publishes the pause bit before those held keys are released. A second pause, or clearing pause, does not release again. A resume token works only while that exact pause word is still current. Tapping a key this run already holds records an untracked release and presses it again only when the user is not holding it, without clearing the synthetic hold. A finger on a key this run did not press still records a normal tap. The 35 ms hold and 30 ms gap are not workflow waits. A newline or tab in typed text is an Enter or Tab tap. Every other character is a Unicode down and up for that UTF-16 unit, and it is not tracked as a held key. A known key edge, including a session release, is recorded as a set-1 scancode with the virtual-key field cleared. An extended key sets that flag. An unknown key keeps the virtual key. A client-only cursor move posts a mouse-move whose key word contains Shift, Ctrl, and the left, right, and middle buttons. Alt and the side buttons are left out. A screen click places the cursor once, then sends button flags with no movement in the packet. Release skips that placement, except a wheel. A screen tap is a separate down and up. A cursor tap sends both together. When a target window is known, a current-position tap of the left, right, or middle button posts into that window instead: button down, then button up. The key word carries Shift, Ctrl, and the other held standard buttons, and the point is clamped inside the client. A missing cursor point stops the remaining taps. The 1 ms gap still sits between taps. Hold, release, a wheel, a side button, and a tap with no window stay on cursor packets. A window that is no longer open is not a known window: that tap stays on cursor packets, a client move is not posted, and a fixed client click sends nothing, including its modifiers. The block still reports success. On an open window, a client point that cannot become a screen point sends nothing, including its modifiers. A last-match screen point that cannot become a client point is a cursor click at that screen point, with no 16 ms placement wait. A requested custom or percent area that resolves below 2 pixels is an empty capture and is not searched as the whole image. When the live window frame differs from a template's capture frame by more than half a percent, and both axes stay between 0.1 and 4, that template is searched at the geometric-mean scale. A target-window search prefers a usable screen copy, then a usable full-screen crop, and otherwise keeps the window copy even when it is black; with no window the search runs only when running without a target is allowed, and a physical rectangle prefers a usable desktop copy before a usable bit-block copy, replacing a black physical result with the region fallback. Before each image search, pointer overlays this process still owns must hide within one shared 200 ms budget; a window it no longer owns is skipped, and a missed deadline or failed hide stops that search without a capture or a detection failure. Side buttons carry XBUTTON1 or XBUTTON2, and a wheel carries plus or minus 120. A fresh placement waits 16 ms, a screen tap holds 12 ms and waits 8 ms before the next tap, a cursor tap waits 1 ms, and a wheel waits 10 ms. A point already within 2 px is not placed again. A key tap waits 35 ms between its down and up. A same-key pulse waits 30 ms after the untracked release, including when the finger is still down and the press is not repeated. A plain press or release does not wait. These waits are not workflow sleeps. Real `SendInput` is still C++. A trigger pauses the other live runs and puts the cursor back only after its own pause ends. A newer trigger does not stay paused by the older one. A pause made by hand stays paused. Stopping the controller releases those pauses and does not move the cursor. A saved trigger watch starts again only for an enabled trigger that still has an image search. A watch owned by another profile is left alone. A save that fails keeps the old list. Restarting a monitor waits until the list pass finishes, and a replaced run is not launched. A toggle hotkey starts or stops only while that same document is still current. A hold press is accepted once and is dropped when the document changes before it starts. Releasing a hold stops only the session that was released. A hold tap starts again only while the same session and the binding copied at the start are still current. A late completion cannot finish a replacement. A failed or replaced start stops only the token that was just returned. One worker schedules every hold tap. Replacing a lane stops the old run and keeps the new token. A tap still in flight cannot finish that replacement. A paused lane emits nothing while another lane keeps tapping, and releasing the key finishes the paused lane. An older match cannot move a newer mouse lock. Releasing the newer lock restores the older point, and a lost window drops only that lock. A first-template ROI edit stays on the frame captured for that session. A later edit, a replaced block, or a lost window cannot confirm it, and cancelling discards the staged rectangle. A capture target follows the focused window when that window matches the profile, keeps a live run on its locked window, and lets an idle or watching run move when that window is gone. A pointer pulse stays on the run that showed it. Moving that run retires only its old frame, and publication waits until the last capture copy is released. A window edge is chosen from physical half-open bounds. A caption uses the fractional client point, and a retired controller skips the rest of that read. A close saves the project, settings, and memo once. A failed save, or a coordinator that disappears during the save, leaves the app open. A context snapshot is published only on the cache's owner thread. Replacing the provider during that read keeps the new text, and a failed or retired read keeps the last good one. A repeat keeps the delay and failure limit from the last published snapshot. A finite count stops at zero, consecutive detection misses stop at that limit, and a closed gate or a stop ends a hold while its latch is still down. A repeat's worker updates coalesce into one GUI wake. A restarted session ignores the old channel, and destroying the publisher during timing or log skips the later batch. A live workflow keeps its cloned blocks until the run is idle. A background run with the same feature id keeps its own blocks, and a worker keeps the repeat snapshot after the configurator is gone. A same-profile foreground change resets the hotkey latch once per window. A newer foreground replaces a stale notice. A manual completion wins a burst of automatic ones, and a flush that starts a profile change does not resume in that same pass. A background profile keeps its own gate, and an explicit stop is not launched again. Center pin keeps the gap between the visible frame and the raw window. A failed save does not move the window. A burst defers the correction until the run is idle, and one queued pass handles repeated requests. A hidden, minimized, or wrong-process window is skipped. Two roles on one window move once. A changed document cancels the rest of that pass. The default profile cannot store the option, a closed editor gate or a locked settings file leaves the saved flags alone, and an older document generation cannot overwrite them. A target binding rejects the default profile, a stale ticket, and a closed editor. A locked project keeps the old title and unsaved edits. A locked settings file rolls the project file back. If that rollback cannot be written, the editor keeps the old title and the newer file stays on disk until a later save repairs it. The sub window is stored on its own. An empty program clears the old executable. Reloading the profile retires the previous ticket. Program settings ignore a blocked open and a cancelled dialog. A changed profile warns and saves nothing. A failed profile or global save still publishes the cached values and does not restart. Replacing or deleting the owner stops the rest of that pass. A declined or failed administrator restart stays in the current window, and a successful launch quits once. A cancelled or replaced window pick does not bind. A changed document or process rejects the pick. A failed save warns and does not flash the window. A queued highlight is dropped when the document changes. A missing tray leaves a failed close on screen. After that failure, closing again hides to the tray. A committed exit does not reopen. A timed status returns to the lasting one, and deleting the shell while the title is published does not restart that timer. A global or unbound profile does not read a window. A wrong process cannot replace the saved binding. A minimized window loses to a visible one. A running capture is not retargeted, and a missing program path is learned only while idle. Destroying the reader during a step skips every later step. A prepared run keeps the window title and program path together. A closed target gate or a burst that already fired does not activate again. Preparation leaves a stop or a pause in place, and a stop requested before that run is ready still stops it. An older ROI preview cannot close, select, or edit a newer one. A failed or reentered show drops the obsolete window, and a stale visibility check cannot hide the replacement. Closing an editor releases only that editor's preview. A locked profile list keeps the old name and the old profile. A locked package puts the moved folder back. An unlocked rename and delete stay, and the default profile cannot be deleted. A locked profile order or default role keeps the old list and files. A duplicate order is rejected. A locked removal backup stays until the lock clears, and a missing recovery folder blocks an empty profile from being created. Repeated package requests for one profile keep only the latest and run one at a time. A paused request can be discarded. A failed seal can be retried. Dropping the scheduler leaves a started seal free to finish. A package omits recovery history, and a locked archive keeps the previous bytes. A locked profile edit keeps the old files and the old name. A changed generation or a failed snapshot cancels the edit. A committed edit keeps the workflow and publishes once. Making it the default clears the window bindings. Adding and removing keep the current profile. Deleting the editor during the snapshot cancels safely. An interrupted edit restores the old files, and a locked backup keeps the new files. A copied feature keeps its repeat count and gets a new id. A matching image name leaves the old file and writes the new image beside it, and a group the destination does not have is cleared. A delete looks the feature up again after the stop, so an earlier row removed during that stop cannot erase the wrong feature. A replaced document, an edited feature, or a changed inactive file cancels the delete. A nested delete does not run. A retired controller reads nothing. A library save that already landed still counts when a warning deletes the controller, and it does not publish again. The new id is stored before the list refresh. Removing a feature stops only the run that belongs to that profile. A project-only undo puts the project file back and leaves the library file. A failed save keeps the history and the current files. A locked library folder moves the profile folder back and keeps that undo. A new edit clears redo. Undo stays within twenty steps. A path outside the data folder is rejected. A damaged snapshot does not erase the live files. Feature edits restore only the project file, while a library or unknown edit restores both trees. A copy in progress keeps the owner thread alive and rejects another undo. A repeated library save is stored once. Importing a missing entry fails and the next entry lands at the chosen row. A generation or profile change cancels before anything moves. A nested save sees the batch is busy and the outer save still finishes. A locked project file keeps its old bytes. Reordering the library follows the selected rows, a locked list file keeps the old order, and a removed entry cannot escape the library folder. A second update check drops the first reply. An automatic install waits until the run stops, and a failed install does not retry by itself. Bad release text keeps the known update. A stopped window cannot start another check. A download whose save fails never reaches the launcher, and the next try reaches the launcher without starting a program. A formula keeps multiply-before-add order and rejects leftover text, a double dot, or division by zero. A broken project file leaves the remembered folder alone. Eight older copies are kept, the newest is the copy from just before the last save, and a history path that is a file leaves the current project untouched. A matching download digest is accepted, and a wrong size, digest, or missing digest is not. An outside image is copied into the profile archive without changing the source project, and a later pack fails when that image is gone. An archive that points outside its own folder is refused. A Korean image still resolves after its source folder is gone. A missing project, broken text, a settings list, or plain text leaves the current profile alone. Unsafe names, a matching case alias, and a symlink are refused before any folder is created. A locked profile list rolls the new profile back, and a later open fills only missing files. The same feature in two profiles keeps separate run notes. A library preview does not keep those notes or the saved selection. A foreign run cannot overwrite them. Switching back restores the earlier note. A replaced document stays held until that refresh finishes, and a removed editor does not ask again. A save to another file also updates the profile copy. A locked profile copy keeps the other file and the unsaved edits. A read-only open updates the profile copy and leaves that file alone. A pinned editor does not switch, and the last request in a quick series is the one that loads. Deleting the editor during the save still leaves the new file, and a removed profile is not created again. A save under a new name updates both copies, and a cancelled export does not pack. Restoring a copy reloads that text. A changed document cancels the save, and a second command does not open another dialog. Closing the editor during the dialog does not write the file. A blocked import stays on the current profile, and a packed profile becomes the open one only after preparation finishes. A library save copies an external Korean image, refuses an unlisted choice, and cancels when the list or owner changes. A newer preview survives a failed one. A partial import reports the failure, and both copied images stay readable. An undo command keeps the reason copied before the save, so a later edit does not widen that undo. A failed save reports once and blocks another command. A retired command does not publish, and a restore that already finished stays finished. A memo and a package pause are put back only for the borrow this command took. A closed memo stays closed until it is opened. A failed save or read keeps the previous note and window. Closing for shutdown remembers that it was open, and a retired window cannot clear the one opened after it. A left or right modifier the user is already holding is not tapped, and ending the run releases only the keys this run pressed. The profile list uses the icon of the saved program. A title that matches more than one program keeps the plain icon. Rebuilding keeps the scroll when the same profile stays selected and does not publish a new selection. A separate data folder hides the error window only when a smoke test or an offscreen check is also on. A flag alone, or the folder alone, still shows it. Moving a copied formula shifts only its cell names, and a name that would leave the sheet clears that formula. Inserting a row or column shifts names at or after that line. Deleting a row or column marks a name in the cut as a broken reference and pulls later names back. A price sheet shows a number without trailing zeros, reads a formula from the cells it names, and saves borders, colors, and a per-cell price base. Inserting or deleting a row or column moves those cells and the names in every formula. Moving a block keeps its border and color, and undo puts back the sheet copied before the change. A favorite is added at the front and a saved list keeps the first copy of a repeated id. Listed prices follow the category order, then the name, and the base menu shows currency favorites before the other currency names. A screen drag includes both corners, and a box smaller than 2 pixels on either side is cancelled. The search box is clipped to the target window. The confirm dialog starts 16 pixels from the cursor, flips before it passes a screen edge, and then stays on that screen. A window pick accepts only a visible window from another program, and an empty title uses the class name. A minimized window, our own window, a right click, and Escape cancel the pick. A cursor recording waits at least one second, and Escape cancels it. The hint starts 18 pixels right and 6 pixels above the cursor, and moves left when it would pass the right edge. A point the window can convert is stored in client coordinates.
- `pipbong-vision` matches grayscale and BGR templates with OpenCV `TM_CCOEFF_NORMED`: threshold slack `1e-4`, log-spaced scales, pyramid coarse search, top-left overlap removal, and mean channel-spread rejection at 10. `opencv` 0.92.3 is pinned and `jobserver` is pinned to 0.1.32 so rustc 1.83 can build it. Bindgen needs `LIBCLANG_PATH` when `libclang.so` is only the versioned library.
- ImageFind polling now runs inside `pipbong-engine` when pixels are supplied: empty or missing templates fail before the loop, black frames are skipped, `Any` takes the first template that clears the threshold, `All` requires every template, and the miss limit follows return-to-previous and retry-after-next. Trigger monitoring does not apply that limit. With no used rectangle yet, the strongest peak is kept. After one hit is recorded, a later search skips it only when `find_all` shows more than one distinct copy; a lone copy is reused, and a new `run` clears the used rectangles. Supplied BGR pixels follow `templateColorMode`: a color template matches in BGR and rejects a grayscale region, while Grayscale mode matches the luminance and rejects a saturated region. A one-channel template stays on the gray path. Remembered positions (`rememberMultiMatchPositions`) store every distinct threshold hit from loop 1 as a percentage of the supplied target frame, sorted top then left, and later loops replay that list without capture. The session must be eligible (infinite, trigger, or at least two repeats) and a frame must be present; otherwise nothing is stored, matching the C++ window-percent path. Loop 1's finished message becomes the replay of the first stored hit. A later loop past the list fails with `기억한 위치 부족` and does not mark detection failure. ROI correction stores the loop-1 match rectangle as a window percent, expands it by the block percent (or the feature percent when feature-wide correction is on), and later loops search only that rectangle. The stored percent is session-only. A primed trigger action reuses the monitor's last match, reports `트리거 조건 충족`, and does not capture again; the primed index is consumed only for that block, and an empty template list does not consume it. Used rectangles from the monitor stay for that action. Supplied window metrics map a match center to a client click and a screen point: a client-sized image uses the client origin, and a frame-sized image uses the frame origin. A closed scoped-target gate, and a trigger-monitor yield gate while that block is the monitor, sleep for the poll interval without counting an attempt or capturing. Stopping during that wait keeps the attempts already counted. Several custom search areas are tried in order inside one poll: a black area is skipped without another capture, the message stays inside the area that matched, and the screen point is that area's origin plus the match. A click message stays on the client point, including a relative offset, while the pointer uses the unshifted match screen point and clamps it inside the client. DXGI and BitBlt capture are still C++.

## [0.8.402] - 2026-11-10

- PowerShell scripts containing non-ASCII text declare UTF-8 with BOM so Windows PowerShell on English CI runners does not misparse punctuation before the build.

- Release publication accepts a notes file, requires an existing pushed tag, and delegates process stopping to the checkout-scoped build helper instead of terminating every PIPBONG process.

- Profile export materializes referenced relative/external-root and absolute ImageFind templates plus capture sidecars into private staging, rewrites only the staged JSON to portable relative paths, preserves equal-name files and deduplicates repeated canonical references. Source documents/assets remain untouched; missing templates fail before atomic archive replacement. Ordinary internal-relative packages keep the direct tar path. Import-cache preparation supplies its actual staged asset root, rejecting absolute/escaping archive references instead of reading unrelated local files. MainWindow remains2,495 lines.

- Target detail presentation loads one ProfileSettings value for main/sub process paths instead of two getter-triggered loads, eliminating one metadata check and one cached-settings copy per non-default snapshot while keeping default-profile reads at zero. No whole-app timing claim. User-requested Bugbot-style in-place review covered recent history/profile changes and worker/input/capture bridges; dedicated Bugbot subagent type is unavailable, so this is a scoped manual review rather than an exhaustive automated audit.

- ProfilePresentationSnapshot owns GUI-thread profile/list/target presentation reads and document-title/default-profile projection. ProfileListPresenter keeps rendering value-only ProfileListRow data; MainWindow supplies runtime/window guards and delegates snapshot assembly (2,516→2,495 physical lines). Existing profile rendering/read-only refresh/default/main-sub details regressions remain required. No persistence or window activation/movement is added.

- History push/undo/redo command and failure publication move into WorkspaceHistoryActions; MainWindow wrappers are delegates (2,538→2,516 physical lines). Command reasons/error text are copied before callbacks; empty undo/redo cannot re-publish an earlier failure, and nested error commands are blocked. Baseline8690/UI74 reproduced a project-only checkpoint becoming a workspace undo after its caller reason changed during preparation.
- History actions retain shared operation/controller state across callbacks and event-pumping I/O, retire owner/parent callbacks, and preserve committed restores while suppressing dead UI reloads. Progress dialogs use QPointer with explicit deletion to tolerate parent destruction; memo/package suspension restores only its own borrow. Package nested waits quit on owner destruction and pin input strings before waiting. Actual offscreen/temporary-file retirement and resource-balance checks are required; native input/overlay interaction remains unverified.

- First-template ROI frame ports receive their retained ExecutionContext. A fresh pending context binds the already-selected session title/process before geometry lookup; native bounds resolve that owned HWND and recheck visibility/minimization, frame limits and title/process binding instead of shared capture selection. Staged callbacks freeze/revalidate the binding and cancel an owned pending edit if it changes. MainWindow remains2,538 lines. Ordinary editor/global native capture conversion remains unfinished.

- ROI preview requests now carry separate caller leases and publication generations. Editor rebind/destruction and first-ROI controller dismissal target only their owned preview; older hidden/action callbacks cannot retire or edit a newer request. Indirect ScreenRegionOverlay teardown no longer closes other overlay types; BlockEditorDialog releases its own editor preview. Explicit new screen pick/MatchTest replacement and global shutdown/Esc dismissal remain. Queries recheck their generation before a hide commits, and failed/reentrant preparation cannot claim a newer native window. Native rendering/geometry and shared target resolution remain separate unverified concerns. MainWindow remains2,538 physical lines.

- MouseLockClaims replaces shared mouse refcount/anchor arbitration with controller/context/profile/feature/binding/run ownership, stable owner priority and early-over-feature scope. Older match updates cannot move a newer owner; release restores the previous eligible request. Controller batches publish one physical point and retire replaced/stopped/paused/ROI-waiting/trigger-suspended claims. Native point backend no longer reads shared ScreenCapture to select a window.
- Session mouse providers resolve their own ExecutionContext target and recheck title/process binding, frame validity and integer bounds. Capture generation separates restarts even with a reused context; old captured offsets cannot silently follow a new binding. Launch-time capture/lock moves after context binding/policy synchronization. Synthetic pointer depth is atomic; real clipping/input/hook behavior remains unverified. MainWindow2,537→2,538 lines for explicit mouse-controller teardown.

- Reproduced transfer deletion index drift: stopFeature removed an earlier row, then the old index deleted the tail instead of the requested ID (canonical baseline24191 returned27). FeatureTransferController now leases active/inactive models, freezes host callbacks/input strings, coalesces nested work and rechecks document/root/revision plus feature JSON after stop. Inactive JSON bytes/known profile are revalidated to prevent overwriting replacement or recreating a deleted owner.
- Transfer output IDs/cache invalidation precede UI/package callbacks; post-commit controller/owner destruction suppresses later publication without falsely reporting that a committed operation failed. MainWindow supplies shared model/revision, scopes stop by profile+feature and retires transfers on successful shutdown/teardown. MainWindow2,533→2,537 physical lines (composition guards). Partial missing-assets and individual file commits retain existing semantics; no cross-file transaction/external-writer lock claim.

- Library save/import/profile-copy now uses the active workspace runtime asset root and a staged inactive destination model/root pair, rather than always using the canonical profile directory. External-document Korean PNG save, original-source removal, active/inactive import and collision-remapped copy are checked through actual ExecutionContext/TemplateCache pixels. Asset rollback on a later model-save failure and concurrent external writers remain unimplemented.
- FeatureLibraryActionsController owns library save/import/delete dialogs, drag/drop/reorder orchestration, result summaries, list refresh and leased preview publication; MainWindow2,780→2,533 physical lines. Source tickets pin project/profile/path/directory/generation, QPointers and library mutation-attempt revision. Modal gates block hotkeys/nested commands and release before persistence. Heap/QPointer dialogs tolerate parent destruction; save also fingerprints feature JSON. Batch requests revalidate the caller after the event-pumping checkpoint; reorder carries the same caller guard. Partial successes remain explicit; success messages pin destination profile names and confirmation/warning text is plain text. Local revision does not lock concurrent external filesystem writers.

- TargetPanelController owns target action enabled/tooltips, result presentation and one250ms refresh timer. MainWindow2,849→2,780 physical lines; it supplies read-only source snapshots. Unbound help names the actual main/sub '지정' buttons. Source/profile/document revision and QObject lifetime guards reject stale renders; shutdown/deleted views stop the timer. TargetWindowDetailsController snapshots callbacks/window readers, coalesces nested refresh and guards after idle/read/apply/save/list callbacks, including self-destruction. Its own successful process-path healing updates the expected source before later UI callbacks. Native pointer lock/capture remains a separate unfinished ownership issue.

- Package import now snapshots, validates and rebases relative-asset roots in private staging before registration. File-menu preparation runs on a worker; source/lifetime tickets reject stale results, busy editing defers commit, and completion rechecks outgoing persistence. Manifest failure removes only newly owned paths and retains selection/list. Legacy package recovery rebases missing project JSON and fills missing files while preserving current settings/memo/assets; project JSON is published last. Absolute/external assets, cross-file power-loss atomicity and concurrent external writers remain unproven. Legacy synchronous API/startup recovery still performs archive I/O synchronously. ExecutionContext joins UTF-8 filesystem paths and the template loader opens native paths then decodes image bytes, covering Korean roots and filenames.
- Canonical-only checkpoints reuse the guarded persistence path, reject deleted/recovering profile owners and cannot recreate a removed workspace directory. Checkpoint success also requires that callbacks leave the same source fully saved; new edits or replacement during publication block the transition. A real pending-external-source/removal fixture covers the no-resurrection boundary.
- Export asks for its destination before synchronous package work, so cancelling the chooser does not wait for or start an explicit export/seal. The ordinary outgoing document checkpoint/autosave remains independent. Recorded chooser/packer ordering is covered.
- Extracted File/Help menus and new/open/save/Save As/recovery/package import/export orchestration into ui/DocumentActionsController; MainWindow2,986→2,849 physical lines. Commands pin document/profile/path/generation/directory/name across modal/pack callbacks, gate hotkeys during selection, reject nested/stale/deleted commands and keep domain persistence separate. Import checkpoints outgoing document/settings/memo before selection changes. Export now respects settings/seal failures rather than silently continuing.
- Reproduced external Save As divergence with a real-file baseline: the external file was current while the canonical profile JSON used by reload/sealing was stale. Writes now require both primary and canonical commits before publishing success/path/clean state. A failed canonical commit explicitly reports a written external copy, retains the old path and dirty model and skips package publication; it does not claim cross-file atomicity or roll back the written copy. Each individual file retains QSaveFile/history behavior.
- Clean external-open documents carry a pending profile-snapshot flag. Checkpoint mirrors their model to canonical storage without rewriting a read-only source; sealing checkpoints first and dirty scheduled seals defer until save. Shared write tickets pin models and reject reentrant source replacement/deletion; install callbacks stop stale publication after source replacement. External asset-root materialization into a self-contained package, concurrent writers and power loss remain unproven.
- Added Save As/autosave/re-entry/canonical-lock/partial-result/retry and actual ZIP/template roundtrip checks, plus offscreen QAction/modal/recovery/import/export lifetime checks and actual MainWindow delegation/reload/shutdown. No native input/dialog-driving claim.

- Native pointer overlay operations now verify current-process ownership, registered class and layer token before rendering/hiding/destroying an HWND. External destruction detaches the handle and queues token-scoped retirement; a stale/reused handle cannot be reused as another layer or closed as an unrelated window. Recorded identity rejection is covered; actual desktop overlay handle destruction/recreation remains unverified.
- A required package rerun hit the existing1000ms Wait-engine stop assertion once after the canonical build passed. Cause remains unproven; engine stop/reset ordering is already mutex-protected. Keep that deadline, add bounded isolated64 immediate normal/prepared and16 forced claimed-context handoff checks plus failure-state/worker diagnostics. Do not claim a cancellation-race fix or attribute the original2181ms hang from this single failure.
- Run pointer feedback now carries its owning ExecutionContext and resolves a physical client-area frame from that context's HWND, constrained by the frozen title/process binding. GUI delivery snapshots the frame; it is not a capture-time coordinate record. Native overlays use separate owner/context/frame layer tokens, bounded to16 layers and16 pulses per layer. Moving/replacing one source retires only its own old frame, avoiding retargeting peer pulses. Idle editor preview retains its separate shared-idle binding scope.
- Replaced the unbounded worker→GUI feedback hide with a capture lease and one200ms hide budget shared by all snapshotted owned overlay HWNDs. GUI pulse/timer publication is suppressed through pixel copying; registration/handle snapshots are synchronized, native messages run outside the lock, and failed hide aborts image detection with an explicit message. This addresses a potential wait cycle, not a proven cause of the original2181ms GUI stall. ROI flash/native mouse-lock still use separate legacy paths.
- Added recorded owner/frame/lease/layer-cap/binding/timeout checks, concurrent capture registration and actual queued presenter frame/context/lifetime checks. No native message, overlay movement or physical input is exercised by those fixtures; real desktop overlay placement and game delivery remain unverified.

- Extracted WorkspaceEditorController for owner-aware workflow binding, legacy selection preferences with stale-ID fallback, running-feature auto-selection and run visuals; MainWindow3,096→2,986 physical lines. Live timing/highlights require the owning profile, active model and actual displayed feature; library preview is read-only and excluded. A partially switched profile/model freezes projection until ownership agrees. Pending Hold visuals query source-scoped tickets without consuming them.
- WorkflowEditorPanel retains shared document/preview leases until rebinding, caches the prior feature ID and detaches it before preview cleanup. Scoped in-memory feedback separates same-ID profile/document/library models while preserving completed feedback within its scope. Binding epochs reject synchronous Qt callback replacements; source/session tickets stop stale continuations after reentrant replacement/deletion. ProjectWorkspace staging remains unique, with the authoritative installed document shared only for safe view leases. No project JSON format change.
- Added focused offscreen scoped-feedback/lifetime/nested-Qt-binding/owner/preview/selection/source-replacement checks and actual MainWindow publisher/unload checks. Native input, shared capture/mouse anchoring and overlay placement remain unverified and unchanged in this step.

- Fixed native caption coordinates in WindowChromeController: ScreenToClient gives physical client coordinates, then the current window DPR maps them to fractional Qt client coordinates. CustomTitleBar tests that local point directly, avoiding global mixed-DPI origins and rounding across control boundaries. Native resize edges remain physical. Failed/invalid conversions, stale HWND and callback lifetime fail closed. Isolated smoke layout reports now compare direct controller results with real own-window Qt caption/control geometry using read-only coordinate queries; no sent messages, input, movement, resizing or focus changes.
- Extracted GUI context assembly/provider ownership into `app/WindowDiagnosticsController`; MainWindow3,321→3,096 physical lines. MainWindow retires it before teardown. CrashReporter uses `GuiContextCache` tokens: old windows cannot clear new providers, retired/replaced callbacks cannot publish stale results, background threads only read cached text and callbacks/destructors execute outside the mutex. Same-provider recursion and callback exceptions preserve the last good snapshot; cache destruction rejects new registrations.
- Diagnostic context reads now use an atomic poll count and one mutex-protected match-attempt tuple. Other ExecutionContext fields are not thereby proven safe or globally coherent. The diagnostic block label is a GUI-owned copy of a validated queued start event, with an index match; it no longer reads a live worker workflow summary. Background sessions use their started/owned name rather than same-ID active-project names; Hold lane token/engine and first-ROI wait are included.
- Added bounded cache subprocess checks for replacement/retirement/recursive refresh/exception, owner deletion, callback destructor reentry and worker-only cached reads versus GUI publication. Added concurrent match tuple/poll and actual MainWindow provider replacement/teardown/owner/queued-label checks. Chrome cases cover100/125/150/200% recorded conversion, negative origins, fractional boundaries, invalid conversion and handle replacement. Real hardware drag/resize/input remain unverified; direct native-controller evaluation is a separate scope from OS interaction.

- Extracted physical window-edge/corner hit testing, HWND/message routing and show-time frame/round-corner setup into `ui/WindowChromeController`. Native hit testing now rejects failed GetWindowRect reads, unrelated HWNDs, invalid bounds and points outside the half-open window rectangle. Resize keeps fixed-axis/maximized policy and edge-before-caption precedence. Product frame refresh adds SWP_NOACTIVATE; read-only inspection still performs no focus/position/size changes. MainWindow3,453→3,321 physical lines; broader shell goal remains active.
- Extracted modal/source/hotkey gating, settings persistence results, runtime publication and elevated-restart orchestration into `app/ProgramSettingsController`. ProgramSettingsDialog rejects a stale source before preference/startup/elevation setters. Profile/global save failures report an error, publish the already-cached values and prohibit restart; this is not an atomic cross-store preference transaction. Nested feedback dialogs retain their existing independent commit behavior.
- Added `ShutdownCoordinator::handoff`: persist project/settings/memo once under the busy write gate, invoke the successor launcher, then finalize without a second persistence checkpoint. Cancelled/failed launch leaves ready=false and skips finalize/quit; retry remains possible. QObject/QPointer guards protect checkpoint/prepare/handoff when a callback deletes the coordinator. Real UAC/registry/new-process behavior is not exercised by recorded launch ports.
- New window-chrome checks cover eight negative-coordinate edges, half-open exterior and border endpoints, fixed/maximized dimensions, wide arithmetic, native message/foreign-handle/null/failed-read routing, frame/rectangle callback lifetime and actual offscreen shell/title-control dispatch. Settings checks cover owner/generation commit guard, cancelled/nested modal, save failures, runtime callback replacement/deletion, real stale-dialog rejection, save-once handoff ordering/failure/retry/lifetime and actual MainWindow profile/global file locks, log limit and shutdown wiring. Native title drag/resize/DWM effects, UAC, registry reconciliation and actual restarted process remain unverified.

- Extracted Hold fast-path launch/completion and owned coalesced start/end presentation into `app/HoldTapSessionController`. MainWindow3,539→3,453 physical lines; program settings/native chrome remain unfinished. Deferred foreground starts and lane relaunches retain a value-owned binding reader. Empty readers fail closed. First-ROI gates and background owner selection remain enforced.
- HoldKeyTapMultiplexer now returns nonzero per-lane tokens, publishes owned completion and accepts token-scoped stop. A replaced in-flight job cannot erase its successor; retired contexts are cleaned on the worker after the old tap. Reused contexts are excluded from retired cleanup. An already in-flight native tap is cooperative and may finish; native delivery is not established by recorded-emitter tests.
- Deferred start UI freezes session context/profile/engine/generation (across same-session lane relaunch); deferred end also freezes lane token and requires an inactive Hold. Completion validates token/owner before mutating flags, tolerating only its own user-stop generation change. Lifecycle final-flush/status/cursor cleanup revalidates its original run before erasure; engine completion reacquires after flush/loop publication. Fast-path foreground resume dispatches without a WorkflowEngine, and waiting-session iteration tolerates launch-time removal.
- Added recorded-worker in-flight replacement and real queued old-completion restart checks, frozen/prepared binding and missing-reader checks, same-ID/context/generation UI/end isolation, launch/publication reentry/deletion/failure checks, and actual offscreen MainWindow foreground resume/start/end/final-flush replacement/checkpoint fixtures. No native tap, hook, mouse movement or game delivery is driven by these checks.

- Extracted workflow clone/refresh/defer, context binding/directory, idle policy application, repeat config/value callbacks and worker gate/option publication into `app/RunSessionResourcesController`. Active edits now reject a background same-ID owner; batch updates use the owning feature rather than active-project collisions. MainWindow is now3,539 physical lines (3,645 before this step); Hold launch/completion UI, settings and native chrome remain.
- RunUiPublisher channels bind profile/context at begin; replacements without begin cannot receive old statistics. UI strings/timing are captured before side effects, then registry/context ownership is rechecked before log/afterBatch. flushAll and timing/log callbacks guard publisher lifetime. Resource worker callbacks own controls/channels only; idle guards avoid live policy writes, while options/gates use atomic publication. Other shared ExecutionContext fields and native capture/mouse/input are not thereby proven safe.
- Added real Wait/deferred/deep-copy, same-ID background binding/options, context and status reentry, detached async value callbacks and actual shell channel/directory/checkpoint checks. Extended publisher checks cover profile/context replacement without begin, node replacement from timing and publisher deletion from timing/log/flushAll, preserving the existing100000-update coalescing and300-repeat tail tests.

- Lifecycle explicit stop and both session erase paths now retire matching first-ROI previews without recursive host cancellation. The wait flag clears, queued edits become inert and dismissal runs on the next UI turn only if no newer preview exists. Settled launch cleanup is ignored to avoid a second delayed global dismissal. Actual pending-trigger stop, replacement during queued retirement and settled-launch cleanup are covered with recorded preview ports. Native RoiPreviewOverlay remains a global instance shared with ImageFindEditor; cross-editor native overlay identity/dismissal isolation is not established by these controller tests.

- First-ROI waiting is now explicit GUI session state (`awaitingFirstTemplateRoi`) with central `SessionRunPolicy::allowsPreparedLaunch`. Trigger monitor supervision previously saw an idle Monitoring session and could restart it before ROI confirmation. Supervision/scoped foreground reconciliation/resume and workflow/trigger/action/Hold launch entries now respect the gate. Confirmation or a valid failed-show fallback releases it; cancellation clears only its owned wait. Actual prepared-trigger integration records zero automatic starts before confirmation and positive monitor/scoped resumes after it. The policy is covered through these meaningful controller/lifecycle regressions, not a duplicate boolean-only assertion.

- Extracted first-template ROI editing into `app/FirstTemplateRoiController` and guarded callbacks with frozen document/profile/generation, session context/engine and original feature/block JSON identity. Edits stage until confirmation; cancellation discards and erases only its owned waiting session. Confirmation revalidates after dismiss/publication and launches once; a separate confirming phase handles synchronous preview replacement. MainWindow is now3,645 physical lines (3,735 before this step); workflow resource/Hold, settings and native chrome responsibilities remain.
- Filtered invalid/tiny ROI entries retain original source indices; edit coordinates use one captured physical target frame, including negative screen coordinates. Optional `RoiPreviewOverlay::EditableOptions::fixedTargetBounds` keeps that frame in the native adapter; default editor behavior is unchanged. Initial target selection still reads shared capture and actual native overlay identity/position/drag/movement/input remain unverified.
- Added recorded-preview/launch checks for staged/cancelled/confirmed edits, source and block destruction before queued callbacks, same-ID context/preview replacement, dismissal/publication reentry, failed-show fallback, synchronous confirmation, controller lifetime (including destruction during validation), and actual offscreen MainWindow waiting/dirty/dispatch/checkpoint. Native overlay/input is not driven by these tests.

- Extracted widget construction/appearance, pane minimums and layout-state registration into independent `ui/MainWorkspaceView` (QMainWindow container only; no MainWindow/model/engine/profile-transition dependency). MainWindow keeps28 non-owning widget aliases for existing application wiring plus the component-owned state-manager alias. It is now3,735 physical lines (4,193 before this step); native chrome, Hold resource/completion/first ROI and program-settings responsibilities remain.
- Preserved existing layout settings IDs, styles, parent tree and initialization order. The view initializes its owned UiStateManager once; its timer and captured hooks are destroyed with the component. Added actual offscreen independent construction,500ms save timer, legacy/canonical row/column settings, fresh-window splitter restore/minimum clamp, pending-save lifetime and MainWindow alias/checkpoint checks. Native movement/resize/focus/Z-order remain unverified.

- Extracted tray availability/visibility/restore, explicit close intent, topmost preference, document/status title precedence and transient status timer into `ui/WindowShellController`. Persistence remains the existing shutdown checkpoint; MainWindow keeps event and update wiring plus native frameless hit-testing/resize/corner setup. MainWindow is now 4,193 physical lines (4,376 before this step); full R5 shell/UI assembly and Hold resource/ROI separation remain unfinished.
- A failed explicit quit now clears temporary quit intent, allowing later X-close to follow the configured tray policy. Successful explicit/update exit commits `quitOnLastWindowClosed(true)` and hides the tray only after its save checkpoint succeeds. Failed update checkpoint retains the tray restore surface. Tray availability is re-evaluated before hiding; unavailable/lost tray falls through to checkpoint rather than hiding an unreachable window. Tests record tray/topmost/presentation ports; no native focus, Z-order or tray-menu interaction claim.
- Added offscreen window-shell checks for unavailable/lost tray, failed explicit and update exit, X-close/restore retry, one-time notice, nested checkpoint rejection, successful quit policy, topmost preference signal blocking and shown reapply, real title timer precedence/callback lifetime, and actual MainWindow project-file lock byte retention/unlocked retry, plus a bounded isolated child proving natural QApplication event-loop exit after exactly one checkpoint. Native OS tray delivery, topmost/Z-order behavior, maximize/restore geometry, frameless resize and actual game/Alt+Tab input remain separate unverified areas.

- Extracted auxiliary dialog ownership, open/close/button visibility, per-profile memo binding, tray hiding and shutdown open-state policy into `ui/AuxiliaryToolsController`. MainWindow keeps signal wiring and checkpoint delegates; it is now 4,376 physical lines (4,522 before this step), with the whole shell objective still unfinished. A successful dialog finish retires its active pointer before deferred deletion; an older destroy callback cannot erase a synchronously reopened replacement. Failed memo saves/loads retain the previous binding and visibility; a failed sync no longer falls through to showing the old memo as if it were current.
- Added offscreen auxiliary-tool integration coverage for actual memo persistence, source/destination OS file locks, declined close, successful retry, show/hide buttons, accepted-close immediate reopen/deferred deletion, user versus application-shutdown preferences and actual MainWindow slot/checkpoint wiring. Calculator network fetching, CPU-monitor worker sampling, native tool focus/placement and real game input remain outside this fixture. The reused isolated UI fixture clears prior memo-open preferences at entry, while the dedicated memo cases explicitly exercise restoration. Workspace-history setup creates its memo hidden, preserving the pre-extraction fixture behavior.

- Added read-only toolbar bounds checks: default offscreen 1280×820 contains all eight controls; the same packaged native process reports its Qt widget bounds, font/minimum widths, PID/time and DPR only when isolated SMOKE_CAPTURE is requested. Native DPR1.25 logical1280×820/physical1600×1025 also contains all eight buttons; loop control ends at logical x1260, before window edge1279. Clipping was not reproduced in these conditions, so no toolbar layout change was made. MainWindow remains 4,522 physical lines; the broader shell objective is unfinished.
- Canonical build preparation now selects process-local MSVC `/MPn /FS`, bounded by half the available logical CPUs, estimated1.5GiB free memory per compiler and a maximum8. Unknown memory selects1; explicit `/MP` or incompatible user modes in `CL`/`_CL_` are preserved. It does not change persistent environment settings or add MSBuild project parallelism. Resource/option-preservation and process-scope scripts passed locally and are included in the Windows CI definition (hosted execution not verified). This host selected8; no numerical speedup or live compiler-process count is claimed. API references: [MSVC /MP](https://learn.microsoft.com/en-us/cpp/build/reference/mp-build-with-multiple-processes?view=msvc-170), [CL environment variables](https://learn.microsoft.com/en-us/cpp/build/reference/cl-environment-variables).

- `WorkflowExecutionPresenter` owns prepared/start/block progress/match/timing/attempt/failure/return feedback and trigger highlight mapping in the UI layer. MainWindow retains typed queued signal wiring and lifecycle-finished dispatch. Retired/unowned sources no longer fall back to a global log line; prepared payloads with a different current context are rejected. Copied event tickets revalidate source/context/profile after feedback/log callbacks before mutating the selected view. MainWindow now measures 4,522 physical lines (previous 4,712; -190).
- Workflow event fixtures exercise actual queued MainWindow connections, successful/missed matching with committed-success protection, timing/attempt/failure data, dual-row return flash, scan/click/custom feedback, repeat suppression, background/retired isolation, callback context replacement/deletion, real log flush and unchanged project bytes. The actual offscreen render was inspected with scripted events; `outputs/workflow-events-detail.png` shows matching/timing/log state. Feedback ports carry owner tags, but the unchanged native overlay still resolves shared capture state: native per-session feedback anchoring is not proven. No native overlay/input/capture is exercised by these fixtures.

- `TriggerPreemptionController` owns trigger pause claims, weak peer-context/profile snapshots and nested cursor frames through injectable ports. Same-ID replacement contexts/owners and later manual pause intent are not resumed. Overlapping triggers retain each context's pause until its last claim ends. A newer triggered action first detaches its incoming trigger-owned pause edges, preserving manual intent while avoiding mutual-pause cycles. Cursor frames restore LIFO before resuming peers; out-of-order completion defers and unwinds to the oldest finished frame. Both lifecycle erase paths release preemption; controller shutdown/destruction releases owned pauses without moving the cursor. The controller is destroyed before its referenced registry. MainWindow now measures 4,712 physical lines (previous 4,785; -73).
- ExecutionContext stores pause flag and intent generation in one atomic word. Trigger leases use conditional pause/resume; any explicit manual set/toggle or reset invalidates the old lease. Worker/lane/lifecycle continuation uses `resetStop(false)` to retain the current pause. Hold tap lanes now skip paused contexts before queue/emission, still observe physical release/stop while paused, and poll paused/long-interval lanes within 8 ms without the all-paused busy-loop predicate. A tap already in flight may finish; this is cooperative scheduling, not a guarantee about OS delivery.
- Baseline offscreen fixture (cursor read only, restore disabled) reproduced replacement-context resume and overlapping early resume (`replacement=0 overlap=0`, UI57). Updated fixtures cover manual/atomic pause intent, concurrent toggles, nested/out-of-order cursor recording, lifetime/shutdown, actual MainWindow erase/destruction, real Wait workers and an injected-emitter Hold multiplexer. No native cursor/key injection or game delivery is asserted. Other shared ExecutionContext fields and native mouse-lock anchoring remain unverified.

- `TriggerMonitorController` owns persisted trigger watch restore/prune/persist, timer coalescing and idle monitor-engine supervision without MainWindow/widgets. The lifecycle suppression flag is an alias to controller state; shutdown cancels both timers. Restore freezes owner/project/generation across preparation and start callbacks, preserves callback-driven armed-list changes, serializes reentry and restores suppression on early exit. Pruning never stops a different profile's same-ID session; explicit persistence resolves the started owner. Failed armed-state writes report a warning and retain prior settings for retry. MainWindow now measures 4,785 physical lines (previous 4,883; -98).
- Trigger monitor fixtures cover real settings-file locks and retry, foreign-owner collision, callback generation/list changes, reentry/lifetime, timer stop/coalescing, real Wait-engine restart and replacement context during allocation. Offscreen MainWindow fixtures exercise actual restore/prune slots, suppression alias, validated workspace replacement during restore and shutdown cancellation. Starts are recorded and monitor workers use Wait only; no ImageFind screen capture, native input/hooks or game delivery is claimed. Trigger preemption remains separate pending work.

- `FeatureHotkeyController` owns toggle/Hold dispatch, block reasons, balanced Hold bursts, queued-start document ownership and registration feedback without MainWindow/widgets. MainWindow retains typed wiring; native hooks remain in HotkeyManager and coalescing remains in RunLifecycleCoordinator. Pending Hold starts are accepted once and reject owner/document-generation changes or intervening release. Release retains started-session ownership and stops if a callback replaces that context. Foreground preparation/start-gate code rejects a replaced document before reusing its feature pointer. MainWindow now measures 4,883 physical lines (previous 5,037; -154); shell decomposition remains unfinished.
- Hotkey checks cover scripted blocking/toggle/Hold/lifetime/context replacement, real Wait-engine stop, registration warning/error routing, actual offscreen manager-signal start/stop, quick Hold cancellation, document replacement before queued drain and model replacement inside real foreground preparation. No native input/hooks/game delivery was exercised. The registration-failure Korean typo was corrected and translation context remains MainWindow.

- Profile storage edges: default promotion uses the metadata transaction; failed legacy ordering restores memory and duplicate IDs are rejected. Removal backup cleanup preserves recovery.json until data is gone, retains locked committed backups without blocking usable profiles, and prevents empty workspace regeneration when required recovery data is missing. Actual Windows locks, unlocked retry/reopen and missing-data byte preservation passed; MainWindow remains 5,037 physical lines.

### Added

- `ProfileActionsController` owns add/edit/remove checkpoint and owner/generation validation without MainWindow/widget dependencies. Requests copy the modal-dialog owner, target ID, generation and edits; nested actions and checkpoint-driven controller deletion cancel safely. MainWindow retains dialogs and typed view wiring. Profile actions pin foreground reconciliation, hold an outer package pause across checkpoint plus mutation, and discard only the removed profile's pending package; shutdown cannot interleave an active action. MainWindow now measures 5,037 physical lines (previous 5,039; -2); the small net reduction reflects added validation/wiring, not completion of the shell target.
- `ProfileManager::applyEdit` prepares project/settings/manifest metadata before publishing model/cache changes. `ProfileMetadataTransaction` snapshots at most three metadata files, validates owned paths, journals original/proposed hashes, writes with QSaveFile, and rolls back failed commits without touching profile assets. Startup recovery runs before removal recovery/profile loading; prepared edits restore snapshots, terminal committed/rolled-back journals only clean backups. Cleanup removes backup data before its journal, so a locked backup retains its final marker for retry. Uncertain rollback blocks storage. External Save As documents are outside this canonical three-file transaction; power-loss durability and concurrent external writers are not proven.
- Profile-edit results now return picked main/sub executable paths; manually editing a title clears only that role's stale executable constraint. Successful edits use guarded capture synchronization rather than direct global ScreenCapture setters, preserving running-session capture ownership. Blocked storage rejects new runs/batches and cached settings/package writes. A clean loaded model can close for recovery; a dirty model still cannot bypass persistence.
- Regression checks cover file locks at all three metadata commit positions, actual isolated child termination after each committed file and exact restart byte restoration, finalized-backup cleanup locks/retry, owner/generation/reentry/lifetime, default promotion and add/remove publication. Actual offscreen dialogs exercise add/edit/delete, executable results/typed-title semantics, a real Wait engine's capture ownership, and dirty/clean loaded-model shutdown. Earlier UI fixtures incorrectly used QMessageBox::done for the static question helper; selecting its actual offscreen Qt Yes button fixed the fixture. No native input/activation/window movement was exercised.
- `ProfileRemovalRecovery` runs before ProfileManager loads titles/settings or materializes workspaces. Persisted manifest membership distinguishes uncommitted deletion (restore staged workspace/package) from committed deletion (discard remaining backup). Journals are parsed with size/type limits and direct-root path/symlink/junction checks; malformed membership/journals and destination conflicts preserve data and block initialization rather than creating empty replacement profiles. Startup warnings expose recovery locations. Storage readiness gates profile settings/creation/packaging and workspace writes/replacement/history; an unloaded blocked window can still close without attempting profile saves. MainWindow now measures 5,039 physical lines (previous 5,037; +2 recovery wiring).
- Recovery checks terminate actual isolated offscreen child processes immediately before/after manifest commit, then construct fresh ProfileManager instances. They verify exact workspace/settings/package byte restoration, no resurrection of committed deletion, journal cleanup/idempotence, rollback-conflict retention/retry, corrupt manifest/journal preservation, outside-root rejection and blocked writes. These are process-termination checks, not power-loss or storage-device durability guarantees. Profile editing/CRUD controller extraction, direct capture setters and remaining manifest-operation rollback still need work.
- Reproduced locked-manifest profile failures: rename left an unsaved in-memory name and remove deleted workspace/package despite failed manifest commit. Rename now restores its previous name. `ProfileRemovalTransaction` validates direct-child workspace/package paths (rejecting root escape, symlinks and junctions), records recovery paths, stages files under the same profile root, and only discards backups after manifest commit. Staging/manifest failure restores moved paths; rollback or cleanup failure retains recovery data and reports its location. Successful removal invalidates profile settings/project caches. MainWindow add/delete now stop on failed settings persistence; failed removal reports its error and does not reload another profile. MainWindow measures 5,037 physical lines (previous 5,032; +5 failure handling).
- Profile mutation regression checks use actual Windows file locks: manifest failure preserves memory/active ID/manifest/project/package bytes, a locked package rolls back the staged workspace, and unlocked rename/delete retry succeeds. Existing Release regressions pass. This is not crash-wide atomic deletion: recovery journals/data survive interruption, but startup automatic recovery and forced rollback/cleanup failure fixtures remain pending. Profile edit still has unchecked multi-file/default writes/direct capture setters; CRUD controller extraction and actual failure UI integration remain unfinished.
- The expanded feature-library drawer retries its initial default sizing after the parent layout settles when no saved `libraryVertical_v1` splitter state exists. This fixes the observed fresh-start three-entry drawer showing only one row; saved user pane sizes remain authoritative. Insufficient vertical space no longer passes reversed min/max bounds to `qBound`. Actual offscreen panels verify three rows fit after first layout and a persisted small pane remains unchanged. MainWindow stays 5,032 physical lines; the broader shell and native verification objectives remain unfinished.
- Follow-up source audit (not yet failure-reproduced): `ProfileManager::renameProfile` mutates its in-memory name before manifest persistence without rollback; `removeProfile` removes the workspace/package before saving the manifest and ignores deletion failures. MainWindow profile-edit/delete handlers ignore multiple persistence results. Prioritize failure-path reproduction and transactional CRUD ownership during the next profile responsibility split; these paths are not covered by the library-layout fix.
- `FeatureBatchController` owns multi-item library import/save/remove, cross-profile copy and reorder policy without MainWindow/widget dependencies. Requests freeze profile IDs and item IDs, deduplicate while preserving order, use one undo checkpoint, and verify workspace generation/model/active owner after event-pumping checkpoints and before each item. Busy guards reject nested mutations; callback snapshots and lifetime checks permit checkpoint-driven deletion without a dangling guard. `FeatureTransferController` retains individual mutations and gains optional deferred publication for save/copy; batches publish once. Dialog save/import handlers also reject a changed profile/document after closing. MainWindow keeps dialogs/MIME decoding/result presentation and now measures 5,032 physical lines (previous phase 5,241; -209); obsolete transfer wrappers are removed.
- Batch result feedback reports actual successful names plus explicit completed/failed/cancelled counts instead of silently treating a partial import as full success. Library reorder normalizes unsorted/duplicate selected rows, avoids no-op snapshots, checks persisted order again after the checkpoint, and restores the persisted view after save/checkpoint failures. Core fixtures cover partial imports, owned/generation cancellation, reentry/lifetime, inactive saves, Windows file-lock retention, stale and locked reorder; actual MainWindow fixtures cover production MIME drop wiring, ordered selection, inactive-profile imports, pipeline guards and confirmed preview deletion (offscreen; no native input). Operations remain partial batches, not atomic all-or-nothing asset transactions.
- `ProfileListPresenter` renders value snapshots (rows, active ID and fallback icon) without access to ProfileManager, persistence, capture or sessions. MainWindow delegates rebuilding/selection while keeping a scoped refresh guard. Removed icon-discovery writes to stored executable bindings: viewing a profile list no longer learns a process from a title match. Known executable constraints are normalized and retained; ambiguous title-only matches from different executables use the app icon instead of an arbitrary first window. Icon enumeration is lazy once per rebuild, and fully cached rows avoid it. Default badge/drag restriction, full-name tooltip and delete protection remain; refresh blocks the full selection-signal wave and preserves scroll after synchronous item layout.
- Actual MainWindow offscreen checks compare all profile file bytes before/after refresh, assert unchanged active ID and known/unknown executable bindings, and retain main/sub capture sentinels. Scripted icon tests cover same-title foreign processes, normalized executable identity, ambiguous title-only fallback, default/delete guards, full tooltips, signal suppression, cached reads and nonzero scroll retention. Canonical Release regression checks pass; these tests do not exercise native icon acquisition or native input. MainWindow now measures 5,241 physical lines (previous phase 5,353; -112); profile CRUD and feature/library action orchestration remain pending.
- `SessionInputCleanupController` owns run-start cursor capture/restoration and Hold-release policy without MainWindow/widget/model lookup dependencies. Sessions snapshot the started virtual key and feature name; explicit stop, Hold-ended and finalization reuse that snapshot after model edits, profile switches or owner deletion. Targeted mouse cleanup resolves the session's locked title/executable pair (prepared-context fallback, without weakening a known same-title process constraint), never the shared capture target. Started-name feedback also avoids active-document feature-ID collisions. MainWindow now measures 5,353 physical lines (previous phase 5,419; -66); duplicated cursor/mouse-key helpers are removed.
- Native Hold mouse-UP delivery validates HWND/PID/executable before and after client-coordinate lookup. A missing/replaced/invalid target or failed PostMessage retains the existing synthetic-UP cleanup. Keyboard cleanup deliberately remains global injected-state cleanup, with existing modifier protection; this is not a guarantee that all cleanup is window-local. Recorded production-backend checks cover all five mouse buttons, signed client coordinates, double identity validation, replacement/point/queue failures, keyboard UP and six held modifiers. Side-button messages clear their released low-word key-state bit while keeping the high-word XBUTTON identity, following [WM_XBUTTONUP](https://learn.microsoft.com/en-us/windows/win32/inputdev/wm-xbuttonup); failed queue handling follows [PostMessageW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-postmessagew).
- Synthetic held-key/button sets, ever-injected history, suppress deadlines and keyboard-session snapshots now share one tracking mutex. Pause state is published before draining. Restore/end detach held-input snapshots under that mutex and emit cleanup outside it, preventing iterator races and callback lock recursion while retaining in-flight tracking for subsequent cleanup. A three-writer/three-reader stress fixture and a reentrant recorded-emission fixture exercise this path without OS input. These checks do not prove atomic native emission against in-flight worker input or the thread safety of unrelated ExecutionContext state.
- Actual MainWindow fixtures run prepared Hold/Wait engines through both explicit stop and Hold-ended slots after changing models, switching profiles and deleting the owner. They verify frozen key/name, owned target request, once-only finalization and recorded cursor restoration. Read-only native identity controls accept the existing foreground PID/executable and reject a different PID/executable. No native PostMessage, SendInput, cursor movement, clipping, hooks or game interaction is exercised by these new tests.
- `ForegroundSessionController` owns foreground notifications, gate composition, latch-window identity, one coalesced post-switch timer, Alt release, recent-linked-profile restoration and the foreground finish/resume sequence. It has typed host/port callbacks and no MainWindow/widget dependency. MainWindow delegates these responsibilities and now measures 5,419 physical lines (previous phase 5,587; -168). `RunSessionController` retains per-session wait/relaunch policy; its obsolete finish-gate callback adapter is removed.
- Foreground-stage delivery: canonical incremental build and both scripted/controller and actual MainWindow checks passed. Packaged smoke PID 125212 ran the full 60 seconds with profiling enabled, exited 0 and generated zero diagnostic incidents; 52 PE binaries have no missing imports. CopyFromScreen showed the complete glass UI at physical rectangle (-2720,538)-(-1120,1563), 1600×1025 on DISPLAY3, without activation/movement/resize or fallback capture. This does not verify physical Alt+Tab/hook/input behavior or resolve the earlier transient native stall.
- Same-profile foreground fast paths now reset the hotkey latch once when the HWND changes, including main/sub transitions. A newer cached monotonic sequence supersedes a stale notification. Manual completion dominates coalesced automatic requests, including synchronous and queued foreground notifications caused by its own desktop read; a subsequent genuine foreground event/independent automatic request remains eligible. History/shutdown/profile-install gates prevent unsafe action/resume, and a flush starting a new profile pipeline cancels the rest of that finish sequence.
- Foreground gate composition carries the requested owner's bindings and background visibility rather than mixing them with the active profile. Existing concurrent-background-profile policy is retained when idle, while deleted owners and workspace transitions cannot bypass resume guards. Queued resume ignores an explicitly stopped session. Scripted-port tests cover notification ordering, main/sub latch deduplication, coalescing/manual priority, desktop-read reentry, lifetime deletion, pipeline/history/shutdown, typed feature options and owner lookup. Actual MainWindow checks use a real Wait engine for active registry wiring, transition-start/poll deferral, resume and shutdown; they do not send native input or change desktop focus.
- Foreground-stage input audit baseline (superseded by session input-cleanup changes above): Hold release previously used active-document feature lookup and the shared capture target. Global synthetic-UP fallback/keyboard cleanup remains intentional; real native delivery and same-executable multi-window identity are still unverified. The native mouse-lock backend still follows the shared capture target.
- Critical GUI-pulse reports are built after releasing the profiler statistics mutex, preventing recursive mutex acquisition when a long stall recovers. Profiler files use atomic replacement and check writes/commit failures. The offscreen watchdog probe verifies the recovered critical pulse and a normal process exit as well as the saved hang/thread artifacts.
- Verified forced-stall probe: isolated offscreen PID 81940 blocked for 3,500 ms, saved one complete hang/thread artifact, recorded one critical profiler stall, launched zero detached report viewers and exited 0. The earlier mutex-recursion failure (PID 143300) is retained as the failing baseline; this does not establish the cause of the separate original 2,181-ms native heartbeat gap.
- Final packaged smoke PID 75496 completed the full 60-second run with profiling enabled, exit 0 and zero diagnostic incidents. PE imports for 52 binaries have no missing dependencies. CopyFromScreen was obscured by another application, so the same-HWND PrintWindow fallback was inspected without activation/movement/resize; the internal glass UI remained intact. This bounded smoke is not a proof that the original native transient stall cannot recur.
- Input Pause/Resume feedback now reconciles session mouse locks immediately. Stopping sessions/contexts cannot reacquire locks through reconciliation or late match/progress calls; the actual MainWindow fixture exercises the input-interrupt callback through the mouse-lock controller with a scripted backend.
- Passive diagnostic presentation now requires both an isolated data directory and an explicit smoke/offscreen-check flag. The watchdog and report files remain enabled; ordinary runs retain interactive diagnostics. Hang reports finish heavy artifacts before launching one viewer instead of also blocking the watchdog in a duplicate system-modal warning. The smoke harness enables the existing stutter profiler, uses screen-copy inspection first and validates the entire process lifetime/incident directory. A separate offscreen-only, isolated smoke probe deliberately blocks the GUI for 3.5 seconds after startup grace to verify report completion without a detached viewer; it is never enabled during ordinary startup.
- `InputInterruptController` owns session registration policy and Pause/Stop transitions without MainWindow/widget dependencies. Feature lookup uses the session owner, including background profiles with an identical feature ID in the active document. Trigger-arm persistence chooses the existing session owner rather than the active profile, and a removed owner cannot be revived through the owner-project cache. UI feedback names the owning feature.
- Interrupt-monitor subscriptions retain weak contexts. Queued notifications validate registration generation, handler revision, live context and stop state; re-registering an unchanged live subscription preserves its pending event/cooldown, while replacement/unregister/None/expired/stopped subscriptions invalidate old delivery. MainWindow handlers use guarded receivers. Keyboard-disabled Hold registrations now reject keyboard notifications even when another subscription enables keyboard polling; mouse interruption remains available. Checks inject notification calls and drain only queued meta-calls, without native input or key-state polling.
- `SessionMouseLockController` owns lock-point capture, match/start/cursor precedence, early-loop/failure transitions, active/paused-session reconciliation and one 100-ms anchored-position timer. Native clipping/refcounts stay in `MouseCenterLock`; passive/offscreen QA disables these native ports. A full rebuild of locks now clears stale early-lock claims before reacquiring, and fixed screen locks stop the anchored timer. Negative coordinates and overflowing target-relative offsets are covered by scripted ports. The shared `runSessionPolicyInput` snapshot retains the prior lifecycle policy mapping.
- MainWindow now measures 5,587 physical lines (before this input phase: 5,801; -214). Existing UI appearance is preserved. Pure/controller and actual MainWindow fixtures cover stale notifications, weak lifetime, owner-only Pause/Stop/trigger persistence, deleted cached owners, real Wait-engine cancellation, mouse-lock rebuild, paused peers, failure limits and timer/shutdown behavior. These do not prove native ClipCursor/hooks, real target movement or per-session native target anchoring: the existing native lock backend still uses the shared capture target.
- Locked session-title reads now return directly from `CaptureTargetController::sessionTitleForRun` without model lookup when refresh is not requested. A callback counter verifies zero model lookups on this repeat path.
- Refine the existing painted-glass UI with layered pearl/lilac/sage ambient gradients, a shared `UiAppearance::glassPanelStyle`, fine specular top edges, translucent controls and coordinated title bar, breadcrumb, profile, feature, workflow, target and log surfaces. No native backdrop blur, sampling, animation timer or external UI dependency is introduced. Existing splitter grab areas, column widths and workflow behavior remain intact. Long profile names now elide inside their card instead of overflowing at narrow widths. Validation uses the canonical incremental build, existing offscreen UI checks and passive portable-window captures; native input/target execution is outside this appearance change.
- `CaptureTargetController` owns effective/auto/scoped target selection, constrained visible/background lookup, idle capture application and owner-profile session refresh without MainWindow/widget dependencies. Active-document titles are supplied as values; inactive sessions use their owner's canonical profile bindings/settings. MainWindow now measures 5,804 physical lines (previous phase 6,225; -421).
- Capture selection carries title and executable together, including identical main/sub titles. Sessions retain the selected executable beside the locked title and worker preparation reuses that pair. Legacy title-to-path conversion prefers exact/longer bindings instead of treating every main title containing the sub text as sub. Trigger monitoring can migrate its own context pair atomically without global capture writes; normal live/draining workers and queued/running trigger actions keep their target. Idle missing-target adoption updates the context pair before reuse.
- Known executable constraints no longer fall back to a same-title process in scoped foreground helpers or main-title-only gate branches. Metadata healing only fills missing paths, refuses paths owned by other profiles and chooses the more specific title role. Known nonempty paths are retained on mismatch; after an executable moves, explicit target selection is required. The stored-target panel now explains this recovery step.
- Capture-service global application and foreground-hint application are gated while sessions own capture or workspace/shutdown operations are active; monitor-context refresh remains separate. Existing direct capture mutations outside this service (notably legacy profile-edit/document flows) still need their own audit. Same-executable multi-window identity and external Save As/canonical-profile interactions are not established by the current fixtures.
- Scripted-window regressions cover process/foreground/background/scoped selection, minimized targets, exact/identical titles, owner-profile changes/deletion, atomic context migration, real Wait-engine lock and stale HWND clearing. Actual MainWindow checks retain global title/sub-title sentinels across real Wait engines and manual profile switches using scripted window ports. Read-only native positive/negative controls accept the actual foreground executable, reject a different known executable and retain known metadata/cache. Additional synthetic foreground checks cover missing-path learning and cross-profile path ownership. Native activation/input/capture/game/Alt+Tab are not exercised by these checks.
- `TargetCenterPinController` owns the 200-ms periodic timer, one coalesced initial pulse, per-role deferred force requests, main/sub lookup and duplicate-HWND suppression. It has no MainWindow/widget dependency. A profile/document/binding change invalidates planned movement; editor/history/shutdown/update/profile-transition gates suppress native calls. MainWindow measured 6,225 physical lines at that stage (previous phase 6,333; -108).
- `SessionRunPolicy::allowsTargetCenterPin` considers every session, including background-profile bursts. Explicit forced enable no longer bypasses the workflow movement gate; trigger monitoring remains allowed while action/preparing capture bursts are blocked. `ProjectWorkspaceController::saveCenterPinOptions` checks owner/generation/write gates and commits profile JSON before publishing runtime preferences; a failed save leaves checkboxes/runtime/cache flags unchanged. Passive startup/offscreen QA disables the native center-pin ports; scripted ports exercise the product controller without moving desktop windows.
- Pure center-placement geometry preserves the offset between the visible DWM frame and raw window rectangle. Negative monitors, frame offsets, odd/oversized windows, tolerance/force and integer overflow are checked without calling native movement. Actual MainWindow checks use real Qt toggles, a real settings-file lock and a background-profile Wait engine to cover persistence failure, forced-enable deferral, idle resume, history guards and shutdown timer stop. Real Windows repositioning/mixed-DPI behavior remains unverified.
- Selecting the already active profile now cancels a blocked manual retry as well as a queued transition. A 260-ms timer regression covers the formerly missing blocked/idle case. The target-actions UI fixture explicitly cancels its intentional deferred manual request before continuing binding assertions; its old timing dependency surfaced when the retry fired during later event processing.
- Build/deploy process termination is scoped to the normalized exact `build/Release/PIPBONG.exe` path in this checkout. Other checkouts, portable copies, prefix matches and unknown/inaccessible executable paths are skipped; termination errors propagate. Mock process-API checks pass on PowerShell 7 and Windows PowerShell 5, including case/dot normalization, empty snapshots and termination failure; these tests kill no processes.
- `TargetWindowActionsController` owns click/list picking, hotkey-gate lifetime, prompt/result handling, constrained main/sub show actions and queued waves. It uses explicit native ports and host bindings without MainWindow dependencies. Pick tickets include the source document generation/profile; late results, replaced picks and queued waves are rejected after context changes. Window identity is checked again after the history checkpoint's event loop.
- `ProjectWorkspaceController::commitTargetBinding` guards owner/generation/editor/write conditions and persists main project title plus process metadata before success publication. Settings failure restores the previous project title; if that restoration also cannot be saved, the original model stays dirty with an explicit retry message. This is a compensated two-file operation, **not** a crash-atomic multi-file transaction. Sub bindings persist through the settings file. ProfileManager's two update-binding APIs publish in-memory titles only after successful settings commit; explicit selections can clear an unreadable new executable instead of keeping a previous program's path.
- `SessionRunPolicy::allowsTargetBindingChange` rejects explicit rebinding while repeat/hold/trigger sessions or an engine remain active. MainWindow supplies this policy to the action controller; showing an existing binding is still available when otherwise idle/unblocked. Target-binding actions take a full workspace history checkpoint before modification. MainWindow measured 6,333 physical lines at that stage (previous phase 6,506; -173).
- WindowPicker completion delivery is queued and bound to its widget lifetime; destroying the owner cancels active hooks. Hook-installation failure now delivers the moved completion instead of testing the emptied source callback. Pick/list results retain PID identity (list results also retain the enumerated executable path); the action's live metadata reader checks PID stability. These native hook success/failure paths have not been driven with real OS input; Qt completion dispatch and scripted native-port behavior are covered separately.
- New fixture regressions cover locked project/settings files, metadata/model retention, compensated main rollback, deliberately blocked rollback persistence and successful retry, sub persistence and fresh canonical-profile reload. Offscreen scripted-port checks cover owner/epoch/PID/exe drift, changes during checkpoint, destroyed owners, gate cleanup, success-only waves and constrained sub highlighting. Actual MainWindow integration uses production history/workspace callbacks, a real settings lock and a real Wait engine. No native hooks/highlights, activation, movement or input are used by these action checks.
- `TargetWindowDetailsController` owns display-target selection, live/stored/default presentation state, detail formatting, guarded process-path learning and scale refresh. A per-refresh metadata snapshot and injectable read-only window access keep the controller independent of MainWindow/widgets. The shared `TargetWindowDetailData` is now a model value. MainWindow only supplies the request, binds callbacks and renders the result; its physical line count at that stage was 6,506 (previous phase 6,782; -276).
- Remembered display HWNDs are reclassified against the current profile, including executable constraints; a stale/reused handle or same-title window from another process cannot bypass validation merely because PIPBONG is foreground. Lookup/hint candidates are validated too. Detail refresh performs no idle capture synchronization, HWND writes or process-binding save while a session owns capture (including the old secondary-title write), or during workspace history I/O/shutdown. Read-only details can still render in these states.
- Target-detail regressions cover a synthetic graph of wrong-process/unreadable/disappeared/hidden windows, main/sub/minimized fallbacks, process learning/save/defer guards, case-insensitive paths and field formatting. A conditional native positive control reads an existing foreground window without activation/movement/input. Qt offscreen checks cover detail states/layout and an actual MainWindow with a real Wait engine to protect capture title/sub-title/HWND sentinels. Native game/Alt+Tab/hook behavior is not established by these checks.
- Stored sub-target details retain their sub role when adaptive layout changes density; the resize refresh previously omitted the saved role argument. Offscreen checks exercise wide/narrow changes and the sub/not-running badge.
- `ProjectWorkspaceController` owns the active project/path/dirty state, autosave timer, source-profile settings cache, JSON staging/loading and package scheduling. MainWindow retains view aliases and widget bindings; controllers never include MainWindow. Save As publishes a new path only after a successful write. Source-owner ids remain separate from the manager's currently selected id during staging.
- `ProfileTransitionController` serializes project/settings/memo checkpoints and target parsing before manifest/model publication. The staged model is installed synchronously with the selection; deferred GUI stages use a generation token. Latest manual requests are retained (including a request that cancels an earlier queued selection). Editor/popup/history/shutdown gates defer automatic transitions; committed history reloads have an explicit GUI reload phase.
- `ProfileManager::setActiveProfile` restores its old in-memory id on manifest failure. New profile creation can stay inactive until transition succeeds and rolls back its list/cache/directory on manifest failure. MainWindow's add-profile path uses this mode instead of changing selection before loading the new model.
- Foreground profile deferrals use one coalesced QTimer, reread the current foreground before commit, observe stability/modifier/shell gates, and retain a failed candidate without a self-retrying failure loop. No profile binding healing runs while the editor gate pins the workspace. Native Alt+Tab/focus behavior still requires manual verification.
- Real file-lock regressions cover source-settings and manifest failures, memo checkpoint refusal, corrupt target rejection, model/id coherence, latest manual intent and failed Save As path/dirty retention. The dry-run executable now uses a private INI settings root and explicit test organization/application names; this prevents missing-organization settings calls from invalidating the failure test. Actual MainWindow/FeatureEditDialog offscreen checks verify pinning and post-close transition; a scripted foreground source checks latest candidates/coalescing/failure retention without native activation or input.
- `WorkspaceHistoryStore` owns snapshot capture/staging/swap/rollback/deletion; controller jobs capture owned store/paths/snapshots, never GUI callbacks. QFutureWatcher waits keep events live while a busy guard rejects nested push/undo/redo. GUI preparation/reload callbacks stay on the owner thread. Final destruction joins temporary-store cleanup without processing events on a partially destroyed host.
- `WorkspaceHistoryActions` owns package pause/resume, memo checkpoint/suspension, delayed `WorkspaceHistoryActivity` progress and input/hotkey gating. User input is consumed during the nested wait; automatic save/profile switch/update preflight/shutdown are gated. Source saves remain allowed during the explicit preparation phase. Failed checkpoints abort edits, including FeatureList's new boolean mutation checkpoint; reorder views refresh on rejection.
- Successful workspace restores reset stale memo bindings before profile reload, so the old editor cannot overwrite the restored memo. Dirty runtime feedback is not written over a committed restore. Offscreen actual-window checks verify live heartbeats, progress rendering/input consumption, nested edit rejection, autosave/memo timer/profile/shutdown guards, dirty preparation and memo undo/redo disk+editor contents.
- Fourteen explicit JSON-only feature-list commands use project snapshots rather than copying unrelated assets. Asset imports, library/profile changes and unknown commands retain full-workspace snapshots. Behavioral regressions verify JSON/library isolation for every listed command and full restoration for import/library/unknown examples; prior locked-second-directory rollback and path/corruption guards still pass.
- Worker-I/O probe (128 MiB/521 synthetic files, empty host callbacks) observed push/undo/redo at 270/626/722 ms, 54/126/144 heartbeat ticks during calls, and maximum event gaps 7/8/8 ms (5 ms heartbeat). Builds were also active; these are event-thread observations, not native GUI latency or a controlled speedup ratio. MainWindow still requires further separation; native game/Alt+Tab/physical hooks, fresh VM and hosted CI remain unverified.
- `RunContextController` owns idle context configuration and value-owned worker preparation. GUI-published atomic gates replace scoped-target/trigger-yield callbacks that previously dereferenced MainWindow/Feature/session maps. The preparer owns workflow/context and immutable title/path/options; it cannot clear a stop/pause arriving after enqueue. Shared atomic burst activation tokens replace worker access to GUI hold-burst flags.
- Session target title/process bindings and HWND cache use one context mutex, including GUI-to-worker migration. Worker preparation no longer changes global ScreenCapture target state or invalidates its shared cache. Session activation uses captured title/process constraints; main/sub/auto process routing is checked without native activation. Relative asset paths retain the session owner's project directory across active-profile changes.
- Process-constrained window enumeration no longer falls back to title-only matches when no executable path matches. The explicit title/process lookup bypasses the GUI-selected HWND cache on worker threads; application-thread lookups retain their cache preference. A conditional read-only native lookup check uses an existing visible window as a positive control and rejects a deliberately absent executable path (no window activation/input).
- Retired engine pointers are kept for drain accounting only; engine signals resolve strictly to the current engine identity. Offscreen checks inject queued retired prepared/block/finished signals into production connections, protect the replacement workflow/context/block/count, and verify deferred stop finalization. Additional checks cover real-engine capture yield/resume, missing owner gates, owner profile directories, 20,000 concurrent binding updates, detached gate lifetime, primed trigger handoff and delayed-preparation cancellation. Native activation/physical hook/Alt+Tab checks remain pending.
- A standalone production WorkspaceHistoryController probe with a synthetic 128 MiB/521-file fixture measured push/undo/redo calls at 535/1,275/1,019 ms and maximum 5-ms-heartbeat event gaps at 537/1,279/1,024 ms, with zero heartbeats during each synchronous call. Host save/reload callbacks were empty. This records the synchronous baseline, not actual application GUI latency or a controlled speed comparison; the worker-I/O follow-up is measured separately.
- `RunUiPublisher` owns run timing, log throttling, per-run channels and GUI flush scheduling. Worker iteration updates accumulate before the GUI queue (100,000 synthetic updates → one queued wake before drain); retired runs cannot affect a restarted feature. Flush the final tail before engine completion/teardown. GUI callbacks remain on the owner thread; channel enqueue is synchronized with publisher destruction.
- `WorkerRepeatController` uses captured policy and atomically published option/gate snapshots; fast-repeat and hold-tap continuation no longer capture Feature/MainWindow/session-registry pointers. Hold registration/latches have shared atomic snapshots invalidated on unregister. GUI edits publish new interval/failure options without racing live Feature reads.
- Worker repeat iteration preparation preserves stop/pause requests and advances the loop number on the worker; the loop number is atomic for GUI readers. Tests cover finite counts, consecutive miss/reset, normalized random intervals, option replacement, atomic gate/hold release, publisher lifetime/restart isolation, and a real 300-iteration engine. Actual MainWindow offscreen integration verifies final `루프 300` UI feedback with Wait-only blocks and no native input.
- `ShutdownCoordinator` orders quiescence, project/settings/memo persistence and one-time teardown. Failed saves block close/restart before destructive shutdown actions; updater preflight uses the same persistence checkpoint. Actual MainWindow offscreen integration locks project.json to verify rejection, unchanged disk contents, unlocked retry and idempotence.
- `FeatureTransferController` owns active/inactive profile copy/import/remove and library saves; callbacks publish UI changes. Inactive commits invalidate caches and schedule package refresh. Offscreen tests cover identities/options/group validity, deferred batch UI publication, locked project commit, malformed library types and path-root guards.
- Cross-profile/library template transfers preserve colliding destination images and capture metadata, allocate a new relative path and remap template labels. Library entry/order JSON uses QSaveFile. Failed memo saves/loads preserve the old profile/text; unchanged memo contents avoid redundant writes. Update downloads use private temporary directories and a recording-launcher test verifies the actual verified-download preflight without spawning an updater.
- MainWindow separation continues: `WorkspaceHistoryController` owns snapshot storage/undo/redo; `UpdateUiController` owns update scheduling/button/install deferral; `ProfilePackageController` owns debounce/coalescing/serialized package jobs. None includes or calls MainWindow. The long-term shell/<2,500-line objective remains unfinished; record the measured current line count in the local result artifact (2026-11-09: 4522 physical lines; original commit: 7,839).
- Move execution highlight to `model/WorkflowExecutionHighlight.h`; sessions no longer include a table widget. `PIPBONGSessionBoundaryCheck` compiles the session/registry headers without Qt Widgets include paths/linkage during the app build.
- Regressions cover locked-second-directory workspace rollback, failed-save/history retention, missing snapshot trees, scripted reply replacement, deferred install/retry, recorded production keyboard paths for six held modifiers, and serialized/detached package jobs plus real tar roundtrip/locked-target preservation. These do not prove real-game input, Alt+Tab, physical hook state or external network delivery.
- Workflow editor basic/detail column preference (basic by default), preserving hidden metrics and user widths; offscreen Qt layout regression covers preference, ROI visibility, empty splitter limits and narrow horizontal scrolling. The offscreen test plugin is copied for the build and excluded from portable packages.
- Keep up to eight distinct previous project JSON snapshots in `<project>.history` using atomic writes. File → 저장본 복구 delegates to `ProjectRecoveryController`, validates snapshots, saves current edits before replacement and retains the pre-restore file. Snapshot write failure aborts replacement; local history is excluded from exported profile packages.
- Runtime stress coverage: four hold-tap lanes with an injected recording emitter (no native input), lane release/stop isolation, and one/four real workflow engines performing synthetic image matching while measuring event-loop gaps. These measurements do not validate real-game input latency or Alt+Tab/physical-key restoration.
- Local reliability regressions in `ReliabilityChecks.cpp`: complete formula parsing, invalid project types/version, atomic save/roundtrip, independent mutable template caches with concurrent searches, real engine context release, bounded timeout tracking and queue-time cancellation, and update payload digest rejection. Invoked by the existing workflow POST_BUILD regression.
- `PIPBONGUpdaterSim`: incomplete payload rejection, locked-file rollback, and clean installation tests. Registered all native simulations with CTest; added a Windows build workflow and mocked release-policy checks.
- Opt-in `PIPBONG_DATA_DIR` routes settings/profiles/diagnostics to an isolated directory and skips OS registration sync; `PIPBONG_SMOKE_TEST=1` with that directory starts without activation and closes after 60 s. Optional `PIPBONG_SMOKE_CAPTURE` saves a Qt-generated widget render, explicitly separate from screen/PrintWindow evidence.

### Changed

- Add a quiet glass appearance through `UiAppearance`: pearl/lilac/teal ambient background, translucent tonal gradients, fine edges and muted readable typography. Apply styles once; retain column widths, custom header drag boundaries and splitter minimums. This is painted glass, not native OS backdrop blur.
- Deploy compiler redistributable DLLs using CMake's `InstallRequiredSystemLibraries`; reject packages missing essential VC CRT files. Verify extracted startup with PATH restricted to Windows/System32 and observe app-local runtime module paths; fresh-VM and hosted CI checks remain separate.
- Minimum CMake is 3.25 (preset schema 6); pin vcpkg baseline `c1ce926ddf75f166cbdd444bbaf463410ac99b17`. The existing installed dependencies were reused locally; empty-machine/hosted CI installation is not yet verified.
- Release script checks native exit codes and uploaded asset size and preserves previous releases/tags. These paths were tested with a mocked `gh`; no release was published.
- Portable staging verifies the resolved deletion boundary, rejects linked staging roots and excludes simulation executables/performance reports. Local ZIP extraction/startup is checked independently of the developer build directory.
- Empty workflow panels explain how to create/select a feature and add its first block. The update button describes the current version/check action instead of claiming the installed version is latest before a successful check.

### Fixed

- Restore eleven missing `RunLifecycleCoordinator` declarations and the optional finish-UI argument; the previously failing full app now compiles.
- Preserve worker ownership/shutdown state after bounded wait timeout; do not clear a queued stop on worker start. Queued completion callbacks capture the engine rather than a deletable Worker. Final engine destruction joins its worker.
- Remove the log callback self-reference and clear it after execution. Cached templates share image buffers but no longer share mutable scale caches.
- Reject trailing/malformed/non-finite formulas, catch errors across complete project deserialization, and atomically commit project/profile manifest/settings/memo writes.
- Validate expected update size and GitHub SHA256 digest; validate required archive files before installation, back up overwritten files, restore on copy failure, and retain a backup if restoration fails. This is copy-failure rollback, not a power-loss-safe transaction or independent code signature.

### Removed

## [0.8.401] - 2026-07-30

### Fixed

- Alt+Tab foreground churn no longer stacks automatic profile switches on the GUI thread while trigger **감시** sessions are active — defer until monitoring ends; added foreground stability (320 ms) and longer min auto-switch interval (`ProfileSwitchCoordinator`, `MainWindow::completeProfileSwitchPipeline`, `RunLifecycleCoordinator::finishRunSession`).

## [0.8.400] - 2026-07-30

### Changed

- `RunLifecycleCoordinator`: `onEngineFinished`, `continueRepeatSession`, `scheduleRepeatIteration`, trigger finish/cooldown/relaunch, `launchWorkflowRun`, `launchTriggerMonitor`, `launchTriggerActionRun` (§8.21 R5.2b–R5.2e); `MainWindow` thin delegates; `MainWindow.cpp` ~7833 lines.
- `refreshSessionCaptureTarget` adopts locked capture title with `CrashReporter` breadcrumb (§8.21 R3.3 backlog).

### Fixed

- `scheduleTriggerCooldown` as coordinator member (friend access to `MainWindow` private run APIs).

## [0.8.394] - 2026-07-30

### Changed

- `RunLifecycleCoordinator::abandonSessionEngine` and `schedulePruneAbandonedEngines` — abandoned worker teardown and deferred prune coalescing (§8.21 R5.2a); `MainWindow` thin delegates.

## [0.8.393] - 2026-07-30

### Changed

- `RunLifecycleCoordinator`: `detachUiForProfileSwitch`, `pruneAbandonedEngines`, deferred stop finalize after abandoned worker teardown; removed unused `stopSessionEngineForProfileSwitch` (`RunLifecycleCoordinator`, `MainWindow`).

## [0.8.392] - 2026-07-30

### Added

- `RunSessionRegistry`: dedicated map storage for live feature run sessions; `MainWindow::runSessions()` accessors (§8.21 R5.2).

### Changed

- `RunLifecycleCoordinator::stopAllSessions` — bulk stop for shutdown/update/profile teardown (`RunLifecycleCoordinator`, `MainWindow::stopAllSessions` delegate).

## [0.8.391] - 2026-07-30

### Changed

- `RunLifecycleCoordinator`: `sessionForEngine`, `holdSessionBlocksNewPhysicalStart`, `tearDownAndEraseSessionEntry`, `eraseSessionEntryAndRefreshRunUi`; all `MainWindow` session-map erases route through coordinator (§8.21 R5.2).

## [0.8.390] - 2026-07-30

### Changed

- Removed `MainWindow` pass-through methods for hold-burst coalesced UI; hotkey and engine paths call `RunLifecycleCoordinator` static APIs directly (`MainWindow`, `RunLifecycleCoordinator`).

## [0.8.389] - 2026-07-30

### Changed

- Hold-burst coalesced UI scheduling (`prepareForegroundForHoldBurst`, hold start/end flush, deferred burst side effects, hold feature start/end queues) moved to `RunLifecycleCoordinator`; `MainWindow` thin delegates (`RunLifecycleCoordinator`, `MainWindow`).

## [0.8.388] - 2026-07-30

### Added

- Concurrent run perf hint: when four or more feature sessions are active, a short title-bar message warns that the UI may stutter (`RunLifecycleCoordinator::startFeatureRun`).

### Changed

- Hold-burst UI detection moved to `RunLifecycleCoordinator::isHoldBurstUiActive`; `MainWindow::isHoldBurstActive` delegates (`RunLifecycleCoordinator`, `MainWindow`).
- `RunLifecycleCoordinator::applyRunUiState` asserts GUI thread in debug builds (§8.21 R2.5).

## [0.8.387] - 2026-07-30

### Fixed

- Profile list drag during deferred foreground auto-switch: `ProfileSwitchCoordinator::scheduleDeferredFlush` now receives `flushDeferredProfileSwitchIfIdle` from `MainWindow` host wiring (was unset — deferred flush never ran) (`MainWindow` ctor).

### Changed

- `RunSessionController` foreground-gate reconcile calls `RunLifecycleCoordinator::requestRunUiRefresh` instead of `MainWindow::updateRunUiState` directly (`MainWindow` host lambda).
- AGENTS.md §8.21 **R5.4** controller dependency audit table; R5.5 notes build-time sim only.

## [0.8.386] - 2026-07-30

### Changed

- **`RunLifecycleCoordinator::applyRunUiState`**: feature list run chrome, workflow run button, status bar, trigger restore deferral, and burst-side-effect scheduling moved from `MainWindow::applyRunUiState` (`RunLifecycleCoordinator`, `MainWindow`).
- **`RunLifecycleCoordinator::requestRunUiRefresh`**: run UI debounce/coalesce logic (was `MainWindow::updateRunUiState` body); `MainWindow::updateRunUiState` forwards only.
- AGENTS.md §8.21: R5.3 UI refresh facade done (code); `MainWindow.cpp` ~8727 lines.

## [0.8.385] - 2026-07-30

### Changed

- **`RunLifecycleCoordinator::startFeatureRun`**: full feature-run start orchestration (validation, foreground gate, reconcile, prepare, launch); `MainWindow::startFeatureRun` only wraps stutter scope (`RunLifecycleCoordinator`, `MainWindow`).
- AGENTS.md §8.21: R5.2 start path complete; `MainWindow.cpp` line count updated.

## [0.8.384] - 2026-07-30

### Changed

- **`RunLifecycleCoordinator::activateAndLaunchPreparedSession`**: post-emplace capture lock, multi-session `suppressRepeatUi`, hold list refresh, first-template ROI gate, trigger/hold-tap/workflow launch (`RunLifecycleCoordinator`, `MainWindow::startFeatureRun`).
- AGENTS.md §8.21: R5.2 launch path in coordinator; `MainWindow.cpp` ~8128 lines.

## [0.8.383] - 2026-07-30

### Changed

- **`RunLifecycleCoordinator::prepareNewSession`**: new-feature session shell (engine connect, trigger/hold/repeat fields, hold-key-tap fast-path flag) before `m_runSessions.emplace` (`RunLifecycleCoordinator`, `MainWindow::startFeatureRun`).

## [0.8.382] - 2026-07-30

### Changed

- **`RunLifecycleCoordinator`**: `stopFeatureRun`, `finishRunSession`, and `reconcileExistingSessionBeforeStart` own stop/finish orchestration and stale-session teardown before start (`RunLifecycleCoordinator.cpp`, `MainWindow::stopFeatureRun`, `finishRunSession`, `startFeatureRun`).
- Hold hotkey release and run-end cursor restore moved to `MainWindow` private methods for coordinator use (`MainWindow::releaseHoldHotkeyInputToTarget`, `restoreRunStartCursorPosition`).
- AGENTS.md §8.21: R2 manual checklist user-verified (2026-07-30); R5.2 stop/finish path in coordinator; `MainWindow.cpp` ~9014 lines.

## [0.8.381] - 2026-07-29

### Added

- **`RunLifecycleCoordinator`**: `evaluateRunStartForeground` (R5.1a), `applyUserStopRequestFlags`, `shouldCoalesceRunUi`, `shouldDeferAbandonedEnginePrune`, `requestRunUiRefresh` (AGENTS.md §8.21 R5).
- **`SessionRunPolicy`**: `shouldCoalesceRunUiUpdates`, `runUiDebounceIntervalMs` — single source for multi-session run UI coalesce (§8.21 R2.3).
- **`SessionRunPolicySim`**: coalesce UI + debounce interval scenarios (`SessionRunPolicySim.cpp`).

### Changed

- `MainWindow::startFeatureRun` foreground/capture gate delegates to `RunLifecycleCoordinator::evaluateRunStartForeground`; `sessionFor` → `sessionForId`; stop/finish use coordinator stop flags and coalesce helpers (`MainWindow.cpp`).
- AGENTS.md §8.21 progress tracker R1/R2/R5/R7; R7.1 matrix perf-hint column; `MainWindow.cpp` ~9143 lines (R5.4).

## [0.8.380] - 2026-07-29

### Added

- **`PIPBONGWorkflowDryRunSim`**: retry-after-next, trigger primed action, and trigger monitor match scenarios (`WorkflowDryRunSim.cpp`, AGENTS.md §8.21 R6.2).

## [0.8.379] - 2026-07-29

### Added

- **`ScreenCapture` dry-run injection**: `setInjectedImageFindHaystackForDryRun`, `clearInjectedImageFindHaystackForDryRun`, `setRunWithoutTargetWindowOverrideForDryRun` for `PIPBONGWorkflowDryRunSim` (AGENTS.md §8.21 R6.1).
- **`PIPBONGWorkflowDryRunSim`**: ImageFind match-success and return-to-previous scenarios with synthetic haystack/templates (`WorkflowDryRunSim.cpp`).

### Changed

- ImageFind poll skips ROI flash and match-feedback capture prep when env `PIPBONG_WORKFLOW_DRY_RUN=1` (`ImageFindBlock.cpp`).

## [0.8.378] - 2026-07-29

### Added

- **`PIPBONGWorkflowDryRunSim`**: loop-region scenarios (`LastMatchFailed` / `LastMatchSuccess`, single-iteration exit) in `WorkflowDryRunSim.cpp` (AGENTS.md §8.21 R6.2).
- **`scripts/run-workflow-dry-run-postbuild.ps1`**: runs workflow dry-run sim after PIPBONG link; skip with `PIPBONG_SKIP_WORKFLOW_DRY_RUN=1`; CMake `PIPBONG_RUN_WORKFLOW_DRY_RUN_ON_BUILD` (default ON).

## [0.8.377] - 2026-07-29

### Added

- **`SessionRunPolicy::countActiveRepeatSessions`**: counts active `repeatSession` sessions for multi-hold UI coalesce (`SessionRunPolicy.*`, `MainWindow::concurrentActiveRepeatSessionCount`, `SessionRunPolicySim` `count_active_repeat_sessions`).
- **`PIPBONGWorkflowDryRunSim`**: links `WorkflowRunner` and runs a wait-only workflow smoke test (AGENTS.md §8.21 R6.2); `WorkflowDryRunSim.cpp`, expanded `CMakeLists.txt` target sources.

### Fixed

- **`scripts/run-workflow-dry-run.ps1`**: pass `-RepoRoot` to `Prepare-IncrementalBuildEnvironment` / `Ensure-BuildTreeConfigured` (was failing at runtime).

## [0.8.376] - 2026-07-29

### Added

- **`RunLifecycleCoordinator::policyInputsFromSessions`**: builds `SessionRunPolicyInput` vectors from `m_runSessions` with optional exclude feature id (`RunLifecycleCoordinator.*`, `MainWindow` session policy queries).
- **`scripts/run-workflow-dry-run.ps1`**: manual build/run for `PIPBONGWorkflowDryRunSim` (AGENTS.md §8.12 / §8.21 R6.4).

### Changed

- AGENTS.md §8.21 progress tracker: R5.2/R6.4 notes; `MainWindow.cpp` line count ~9272 (R5.1).

## [0.8.375] - 2026-07-29

### Added

- **`RunLifecycleCoordinator`**: maps `FeatureRunSession` → `SessionRunPolicyInput` and session continuation policy (`RunLifecycleCoordinator.*`, `SessionRunPolicy::shouldContinueSession`).
- **`PIPBONGWorkflowDryRunSim`**: Stage 2 stub executable (`WorkflowDryRunSim.cpp`, `CMakeLists.txt`); AGENTS.md §8.21 R6.1 design table.
- `SessionRunPolicySim` `shouldContinueSession` scenarios (R1.2).

### Changed

- Toggle feature hotkey calls `ensureForegroundReadyForFeatureHotkey` before `startFeatureRun` (roadmap R4.2) (`MainWindow::onHotkeyTriggered`).
- `MainWindow::shouldContinueRunSession` delegates to `RunLifecycleCoordinator` + `SessionRunPolicy` (Hold latch still from `HotkeyManager` only).
- AGENTS.md §8.21: R7.1 concurrency matrix; progress tracker R1/R4/R5/R6/R7 notes.

## [0.8.374] - 2026-07-29

### Added

- AGENTS.md §8.21 **R1.1** MainWindow gate/capture inventory table; **R4.3** hold-latch audit (verified `reconcileHoldBindingDown` not on continue paths).

### Changed

- Session-scoped capture contract documented in `FeatureRunSession.h` and `ExecutionContext.h` header comments (roadmap R3.1); §8.21 tracker notes for R1/R3.

## [0.8.373] - 2026-07-29

### Changed

- Trigger monitor relaunch skips redundant global `ScreenCapture` sync when `lockedCaptureTargetTitle` is already set (first start still applies once; roadmap R3.3) (`MainWindow::launchTriggerMonitor`).

## [0.8.372] - 2026-07-29

### Changed

- Hold / N-repeat workflow loops no longer re-run `refreshSessionCaptureTarget` (HWND lookup + global `ScreenCapture` sync) on every iteration when `lockedCaptureTargetTitle` is already set — roadmap R3.3 (`MainWindow::sessionCaptureTargetTitleW`, `launchWorkflowRun`, `syncRunSessionContext`).

## [0.8.371] - 2026-07-29

### Added

- `SessionRunPolicySim` multi-session roadmap scenarios (trigger watch + hold burst, trigger action + watch, background-style session mix) — R1.3 (`SessionRunPolicySim.cpp`).

### Changed

- AGENTS.md §8.21 R3.2 audit note: `onBlockImageFindAttempt` does not mutate global `ScreenCapture` on the poll UI callback path.

## [0.8.370] - 2026-07-29

### Changed

- Abandoned workflow engines: `pruneAbandonedEngines` performs at most one `stopAndWaitBounded` per scheduled prune tick and re-schedules when more engines need teardown — avoids stacking many 1 ms GUI-thread waits when several sessions stop together (`MainWindow`).

### Fixed

- (Roadmap R3.1) Document session locked capture title and worker poll path in `FeatureRunSession` header comment.

## [0.8.369] - 2026-07-29

### Added

- Track always-applied `.cursor/rules/hold-mode-latch.mdc` in git (hold continuation latch policy; AGENTS.md §8.20 already referenced the file since v0.8.362).

## [0.8.368] - 2026-07-29

### Changed

- Task-close user summary (§9.7, `task-close-summary.mdc`): mandatory **로드맵** line **always last** — beginner Korean snapshot of AGENTS.md §8.21 Progress tracker (R0–R7) + next phase pick; pointers in `brief-korean-replies.mdc`, `ai-governance.mdc`, `architecture-stabilization-roadmap.mdc`, §9.5.

## [0.8.367] - 2026-07-29

### Changed

- Task-close user summary (§9.7, `task-close-summary.mdc`): mandatory **5-line** block adds **앞으로 할 일** (next roadmap / follow-up) alongside **이번에 할 일** (immediate user actions); pointers updated in `brief-korean-replies.mdc`, `ai-governance.mdc`, §9.5.

## [0.8.366] - 2026-07-29

### Changed

- Phase **R2** GUI/worker boundary (AGENTS.md §8.21): worker fast-repeat iteration coalesce runs on GUI thread only; N회 반복 repeat budget on `ExecutionContext` (`m_workerRepeatRemaining`) with GUI sync in `flushWorkerFastRepeatUi`; debug `assertMainWindowOnGuiThread` on run-UI and engine-prune entry points (`MainWindow`, `ExecutionContext`).

### Fixed

- Worker fast-repeat path no longer mutates `m_fastRepeatUiCoalesce` / `sessionFor` from the workflow worker thread (`MainWindow::configureWorkerFastRepeat`).

## [0.8.365] - 2026-07-29

### Added

- **Architecture stabilization roadmap** for 100% AI execution: AGENTS.md §8.21 phases R0–R7 (policy, GUI/worker boundary, session capture contract, hotkey ordering, MainWindow decomposition, workflow dry-run Stage 2, optional concurrency matrix); work packages, grep audits, manual verify, progress tracker; `.cursor/rules/architecture-stabilization-roadmap.mdc`; §9 governance step + §9.5 preference; TOC §8.21 link.

## [0.8.364] - 2026-07-29

### Added

- Mandatory **task-close user summary** for every completed task: beginner Korean **원인 / 해결 / 이번에 할 일 / 앞으로 할 일 / 한줄 / 로드맵** — AGENTS.md §9.7, `.cursor/rules/task-close-summary.mdc`; pointers in `brief-korean-replies.mdc`, `ai-governance.mdc`, §9.5 preference bullet.

## [0.8.363] - 2026-07-29

### Fixed

- GUI hang / `QObject::startTimer: Timers cannot be started from another thread` when multiple repeat/hold sessions run: worker fast-repeat UI flush always marshaled to the GUI thread (`MainWindow::configureWorkerFastRepeat`); `WorkflowEngine` session signals use `Qt::QueuedConnection`; hold hotkey burst coalesces feature-list hold glow refresh (`scheduleFeatureListHoldVisualRefresh`).

## [0.8.362] - 2026-07-29

### Fixed

- Hold mode (**홀드**) no longer stops mid-hold when loop/tap polling calls `reconcileHoldBindingDown`: run continuation and hold-key-tap lanes use poll-safe `isHoldBindingStillActiveForRun` (hook latch); latch reconcile defers hold-end via existing deferred KEYUP recheck instead of immediate `hotkeyHoldEnded` on a single `GetAsyncKeyState` miss (`HotkeyManager`, `MainWindow`).

### Changed

- Documented hold-mode latch polling regression and fix: AGENTS.md §8.20, §9.6 mistake log, `.cursor/rules/hold-mode-latch.mdc`.

## [0.8.361] - 2026-07-29

### Changed

- Feature list **그룹** layout: `FeatureGroupMutation::afterFeaturesReordered` runs after drag-reorder (feature ids, not stale indices); `consolidateGroup` moves only non-skipped members so workflow-burst locks do not block entire group consolidation (`FeatureGroupMutation`, `FeatureListPanel`).
- `FeatureListViewModel::buildRows` emits one group header per `groupId` even when members are temporarily non-contiguous during runs (`FeatureListViewModel`).

### Fixed

- Single/multi feature list reorder no longer clears isolated membership or consolidates using pre-move project indices (`FeatureListPanel::onFeatureRowsReordered`, `onFeatureMultiRowsReordered`).

### Added

- `FeatureGroupLayoutSim` scenarios for partial consolidate with skip ids and post-reorder repair (`FeatureGroupLayoutSim`).

## [0.8.360] - 2026-07-29

### Fixed

- Startup crash / white window after v0.8.359 feature groups: `FeatureListViewModel::buildRows` no longer dereferences a null previous feature when deciding group headers (`FeatureListViewModel`).
- Profile load applies saved collapsed-group state before the feature list is shown (`FeatureListPanel::setActiveProfileId` refresh after `loadCollapsedGroupState`).

## [0.8.359] - 2026-07-28

### Added

- **`FeatureGroupMutation`**: explicit project-level group assign/remove/create/delete/rename/consolidate; `repairOnLoad` on JSON load only (`FeatureGroupMutation`, `JsonSerializer`).
- **`FeatureListViewModel`**: `buildRows` for group headers + features (`FeatureListViewModel`, `FeatureListPanel::refresh`).
- **`FeatureGroupLayoutSim`**: headless layout invariant scenarios; POST_BUILD via `run-policy-sim-postbuild.ps1` (`FeatureGroupLayoutSim`, `CMakeLists.txt`).
- **SessionRunPolicySim** hold/burst scenarios (`SessionRunPolicySim::runHoldBurstScenarios`).
- AGENTS.md §8.19 feature list groups; `.cursor/rules/feature-list-groups.mdc`; §9.6 mistake log for refresh-time repair failures.

### Changed

- Feature list group UI rewired to mutation API — no `repairFeatureGroupLayout` or name-based merge on refresh (`FeatureListPanel`).
- `consolidateAll` skips only features in active workflow burst, not all runs (`groupMutationSkipFeatureIds`).

### Fixed

- Hold repeat: clear stale `holdKeyTapLaneActive` when mux lane no longer active (`MainWindow::continueRepeatSession`).
- Hold latch reconcile skipped during fast-repeat engine run (`reconcileHoldLatchForActiveHoldSessions` + `suppressRepeatUi`).

## [0.8.358] - 2026-07-28

### Fixed

- Hold mode loop no longer dies on hotkey start: skip foreground-gate reconcile during hold burst; do not defer reconcile on hold hotkey launch; avoid stopping the first hold workflow iteration while the foreground gate is still settling (`MainWindow`, `RunSessionController`).

## [0.8.357] - 2026-07-28

### Fixed

- Hold mode hotkey start no longer blocked by stale sessions (trigger watch, tap-lane teardown, or `holdKeyTapLaneActive` flag without a live mux lane): `holdSessionBlocksNewPhysicalStart` gates new physical DOWN; stale sessions are torn down on hold start (`MainWindow::onHotkeyHoldStarted`, `startFeatureRun`).

## [0.8.356] - 2026-07-28

### Fixed

- Feature list **그룹에서 빼기** and drag-out: reorder no longer snaps isolated members back into the group (`consolidateGroupMembers` after move only when siblings remain adjacent); context **그룹에서 빼기** enabled when selected features belong to a group (`FeatureListPanel::clearGroupMembershipIfIsolated`).

## [0.8.355] - 2026-07-28

### Fixed

- Hold mode hotkeys regressed after feature **그룹** edits: group merge/consolidate no longer runs on every list `refresh()` (avoids reordering features during collapse/expand and duplicate `projectModified` workflow refresh); consolidation skipped while any feature run highlight is active; profile load repairs groups once via `repairFeatureGroupLayout()` (`FeatureListPanel`).

## [0.8.354] - 2026-07-28

### Fixed

- Feature list **그룹** no longer shows two headers for one logical group (e.g. Q/E and W/R under duplicate same-name group records): merge duplicate `FeatureGroup` rows by name on refresh and after group assign/drop; consolidate non-contiguous members into one contiguous block (`FeatureListPanel::mergeDuplicateFeatureGroupsByName`, `consolidateAllFeatureGroups`, `consolidateGroupMembers` returns bool); repaired state emits `projectModified` for auto-save.

## [0.8.353] - 2026-07-28

### Changed

- Feature list UI terminology **묶음** → **그룹** (toolbar button, badges, menus, dialogs); removed list hint label and long group-row/list tooltips (`FeatureListPanel`).
- Default new feature group name **그룹** / **새 그룹** (`FeatureGroup`, `JsonSerializer` load fallback).

## [0.8.352] - 2026-07-28

### Fixed

- False **응답 없음** hang reports during the first ~20 s after launch when the GUI thread is blocked on Win32 DirectWrite / Qt font metrics during initial layout (`CrashReporter::installGuiHangWatchdog` startup grace).
- Feature list drag **묶음** pulse animation repaints only the hovered group row when no features are running (`FeatureListPanel::onAnimationTick`).

## [0.8.351] - 2026-07-28

### Fixed

- Feature list duplicate **묶음** headers when adding the last member to a group: `consolidateGroupMembers` keeps all features with the same `groupId` contiguous in project order after assign, drop, and reorder (`FeatureListPanel`, `Project::moveFeatures`); `pruneEmptyFeatureGroups` removes empty groups.

### Changed

- Feature list drag feedback: insertion line hidden on **묶음** row hover; group header pulse/border animation during drag (`FeatureListWidget::hideDropInsertionIndicator`, `paintFeatureListGroupRow`, `ensureListDragAnimation`); hint text distinguishes reorder vs assign; member rows show indent guide line; **새 묶음** reuses existing group name (`findFeatureGroupByName`).

## [0.8.350] - 2026-07-28

### Changed

- Feature list **묶음** UX: single-click group header toggles expand/collapse; clearer group row chrome (chevron badge, **묶음** pill, collapsed hint); muted hint line under toolbar; member feature rows indented; drag feature(s) onto a group header to assign and move into the group; drag group header moves all members together (`FeatureListPanel`, `FeatureListWidget`, `FeatureListItemRoles.h`, `ReorderableListWidget::clearActiveDropChrome`).

## [0.8.349] - 2026-07-28

### Fixed

- Hold mode no longer keeps looping after the hotkey is released during rapid press/release: keyboard/mouse KEYUP ends hold immediately when the key is already physically up; deferred hold-end recheck forces latch clear and `hotkeyHoldEnded` after max attempts; loop continuation uses `reconcileHoldBindingDown` (physical vs hook latch); periodic reconcile on run UI updates when not in fast-repeat worker (`HotkeyManager`, `MainWindow`).

## [0.8.348] - 2026-07-28

### Added

- Feature list **묶음** (groups): `FeatureGroup` model, `project.json` `featureGroups` array and per-feature `groupId`; toolbar **묶음** creates a named group and assigns selected features; list shows group header rows with collapse/expand (double-click or context menu), **묶음에 넣기** / **묶음에서 빼기** on features; drag-reorder and copy/paste use project feature indices; collapsed state per profile in `QSettings` `featureList/collapsedGroups/{profileId}` (`FeatureGroup`, `Project`, `Feature`, `JsonSerializer`, `FeatureListPanel`).

## [0.8.347] - 2026-07-28

### Fixed

- Trigger **감시** no longer spins hundreds of monitor restarts per second when the ImageFind template file is missing or misconfigured: permanent template errors end the trigger session with a clear log line; transient monitor failures defer relaunch by at least 200 ms (`MainWindow::handleTriggerEngineFinished`, `scheduleDeferredTriggerMonitorRestart`, `WorkflowEngine::finished` → `Qt::QueuedConnection`).

## [0.8.346] - 2026-07-28

### Added

- **`LiveSessionLog`**: always-on real-time session log to **`live-session/latest.log`** (repo mirror + `%LOCALAPPDATA%/PIPBONG/PIPBONG/live-session/latest.log`); captures Qt log lines, `DiagnosticHub` app log and breadcrumbs; hang watchdog writes `GUI_HANG_DETECTED` snapshot before heavy crash artifacts (`LiveSessionLog`, `DiagnosticHub`, `CrashReporter`, `scripts/analyze-live-session.ps1`, AGENTS.md §8.18, `.cursor/rules/live-session-log.mdc`).

## [0.8.345] - 2026-07-28

### Fixed

- Win32 foreground WinEvent delivery: `ForegroundWindowMonitor::onWinEvent` is always registered with Qt MOC (slot was `#ifdef`-gated in the header, so `QMetaObject::invokeMethod("onWinEvent")` failed at runtime); hook now queues via member-pointer `invokeMethod` (`ForegroundWindowMonitor`).
- Profile / feature list refresh no longer re-enters selection handlers during rebuild (`MainWindow::refreshProfileList` `QSignalBlocker`; `FeatureListPanel::refresh` blocks list signals then emits `selectionChanged` once).

## [0.8.344] - 2026-07-27

### Changed

- **프로필 편집**: group **대상 창** → **타겟 창**; **메인/서브 타겟 창** captions; live detail under each binding (state, HWND, process, frame/client size, monitor, live title; stored title and exe when not running); 800 ms refresh while dialog open (`ProfileEditDialog`, `MainWindow::onRenameProfile` passes linked exe paths).

### Fixed

- `featureForSession` const cache insert compile error (`m_sessionOwnerProjects` `mutable`); `QtConcurrent::run` discard warning (`MainWindow`).

## [0.8.343] - 2026-07-27

### Fixed

- Profile switch no longer freezes the UI when other profiles still have trigger **감시** / **쿨다운** or hold/repeat sessions: background-profile sessions skip active-profile foreground-gate stop/reconcile storms; gate reconcile is skipped during the switch pipeline and deferred one event-loop tick after load (`RunSessionController`, `MainWindow::runForegroundGateActiveForSession`, `completeProfileSwitchPipeline`).

## [0.8.342] - 2026-07-27

### Changed

- Profile switch (manual or foreground auto-switch) no longer stops all feature sessions: each session stores `profileId`, background trigger **쿨다운** / **감시** and hold/repeat workers keep running on a per-profile channel; UI lists only the active profile’s sessions (`FeatureRunSession`, `MainWindow::detachUiForProfileSwitch`, `featureForSession`, `m_sessionOwnerProjects`, `RunSessionController`).

## [0.8.341] - 2026-07-27

### Fixed

- Profile auto-switch returns to the **default** profile when the desktop is focused (Progman/WorkerW): `ProfileSwitchCoordinator` no longer ignores all shell-transient foreground windows — only Alt+Tab picker, taskbar shell, etc. (`ForegroundWindowMonitor::isDesktopShellHostHwnd`, `ProfileSwitchCoordinator`).

## [0.8.340] - 2026-07-27

### Fixed

- Profile main/sub target bindings no longer cross-contaminate: target detail panel only refreshes stored exe paths for bindings already configured on the **active** profile and does not infer new sub/main titles from ambient HWND/title; last-linked foreground HWND is reused only when it matches that profile’s bindings (`MainWindow::updateTargetWindowDetails`).

## [0.8.339] - 2026-07-27

### Fixed

- GUI hang report no longer blocks on watchdog-thread `refreshContextCacheFromProvider` (Qt widget access while main thread is stuck); defers manifest/diagnostic hub files and thread stacks until after user notification (`CrashReporter::reportGuiThreadHang`, `completeHangCrashArtifactHeavy`).
- Hang detection tightened to 2 s / 250 ms poll; Korean alert uses `MB_SYSTEMMODAL` so it can appear above the Windows “not responding” shell dialog.

## [0.8.338] - 2026-07-27

### Fixed

- GUI hang watchdog: fix `g_guiHangReported` stuck when another crash write was in progress; hang threshold 3 s and poll 500 ms (`CrashReporter::reportGuiThreadHang`).
- Hang reports notify user and spawn `--crash-report` viewer immediately after minimal `report.txt`; heavy thread stacks run afterward (`completeHangCrashArtifactHeavy`, `writeCrashArtifacts` `hangSkipHeavyCapture`).
- Native crash SEH path shows Korean save notification when in-process UI is unsafe (`captureCrashFromNativeFault`, `unhandledExceptionFilter`).
- Startup pending crash dialog no longer dismisses `pending.txt` when `report.txt` is still being written (`CrashReportDialog::showPendingIfAny`).

## [0.8.337] - 2026-07-27

### Fixed

- Profile foreground auto-switch: `ForegroundWindowMonitor` polls `GetForegroundWindow` every 250 ms when WinEvent delivery is missed; warns when `SetWinEventHook` fails (`ForegroundWindowMonitor`).
- Profile resolution prefers **foreground HWND** match against each profile’s resolved main/sub target window before process-path/title heuristics (`ProfileForegroundResolver::profileIdForForegroundHwnd`, `MatchKind::ForegroundHwnd`).

## [0.8.336] - 2026-07-27

### Changed

- GUI hang reporting: `pending.txt` written immediately when the crash folder is created (before heavy stack/minidump I/O); hang threshold 6 s → 4.5 s; skip hang minidump; clear `g_writingCrashReport` after hang capture; recover `g_guiHangReported` when the GUI heartbeat returns; topmost Korean `MessageBox` after hang report plus `QProcess::startDetached` fallback for `--crash-report` viewer (`CrashReporter`).
- Startup crash UI: `startupReportSummary()` shows the latest recent crash folder (72 h) when `pending.txt` is missing; `crash/lastDismissedReportFolder` in `QSettings` (`CrashReportDialog`, `CrashReporter`).

## [0.8.335] - 2026-07-27

### Fixed

- Profile foreground auto-switch: start `ForegroundWindowMonitor` after profiles load (avoids early resolve on empty manifest); heal linked exe paths on all matching non-default profiles before resolve; re-run foreground coordinator when PIPBONG window activates after WinEvent skip (`ProfileForegroundResolver::healProfileBindingsFromForeground`, `ProfileSwitchCoordinator`, `MainWindow`, `ForegroundWindowMonitor`).

## [0.8.334] - 2026-07-27

### Fixed

- Manual profile switch no longer runs heavy workflow refresh, hotkey sync, target-detail EnumWindows, trigger restore, and foreground reconcile synchronously on the GUI thread — deferred to the next event-loop tick after the switch pipeline unlocks (`MainWindow::executeProfileSwitch`, `completeProfileSwitchPipeline`, `loadProjectFromFile`, `loadActiveProfile`, `stopAllSessionsForProfileSwitch`).
- Crash report folder is created at `CrashReporter::install()` so hang/crash artifacts can be written even on first failure (`CrashReporter`).

## [0.8.333] - 2026-07-27

### Changed

- Profile foreground resolve: title binding no longer matches when foreground exe belongs to another profile’s stored main/sub path but the candidate profile has no stored path (avoids browser/unrelated apps matching game title substrings); stored exe must still match when configured (`ProfileForegroundResolver::profileIdForTitleBinding`).

## [0.8.332] - 2026-07-27

### Added

- **`ForegroundRunGate`**: unified foreground/profile run gate (`runForegroundGateActive`, `foregroundProfileMatchesActive`, scoped main/sub match); Win32 helpers in `ForegroundRunGateWin32.cpp`; policy sim scenarios + `ForegroundRunGateSimStubs.cpp` for headless link.
- **`ProfileSwitchCoordinator`**: deferred auto-switch, Alt+Tab deferral, PIPBONG-focus linked-profile restore, manual switch clears deferred state (`ProfileSwitchCoordinator`, `MainWindow` wiring).
- **`TargetWindowController`**: foreground capture hints, linked exe-path heal, last linked HWND cache for target detail panel (`TargetWindowController`).
- **`RunSessionController`**: foreground gate reconcile, scoped-target defer/resume poll, `finishForegroundSessionGate` orchestration (`RunSessionController`).

### Changed

- **MainWindow** delegates foreground gates to `ForegroundRunGate`, profile auto-switch coordination to `ProfileSwitchCoordinator`, capture hint/heal to `TargetWindowController`, and scoped foreground session reconcile to `RunSessionController` (behavior preserved; §8.17 manual regression sheet).

## [0.8.331] - 2026-07-27

### Fixed

- Manual profile selection while PIPBONG is focused no longer immediately auto-switches to another profile: `ForegroundWindowMonitor::syncFromDesktopForeground()` (WinEvent skips own process), activation sync, suppress deferred auto-switch while PIPBONG is foreground, clear deferred on manual switch (`ForegroundWindowMonitor`, `MainWindow`).

## [0.8.330] - 2026-07-27

### Added

- **`ForegroundWindowMonitor`**: single Win32 `EVENT_SYSTEM_FOREGROUND` foreground tracker — `start()`/`stop()`, coalesced `foregroundChanged(ForegroundWindowState)`, `altModifierReleased`, `currentState()` / `currentRootHwnd()` (`ForegroundWindowMonitor`, `ForegroundWindowState`).
- **`ProfileForegroundResolver`**: renamed from `ProfileForegroundSync`; `resolve(ProfileManager, ForegroundWindowState)` — process path → title binding → default fallback (`ProfileForegroundResolver`).

### Changed

- Profile foreground auto-switch and run/capture/hotkey gates read **`ForegroundWindowMonitor::currentState()`** only — **`MainWindow.cpp` has zero `GetForegroundWindow`** (`onForegroundStateChanged`, `applyProfileSwitchFromForegroundState`, gate helpers).
- `loadActiveProfile` ends with `onForegroundStateChanged(currentState())` for startup binding.

### Removed

- `MainWindow` 100 ms `m_profileAutoSwitchTimer` poll, global `foregroundWindowEventProc` / `g_foregroundSyncMainWindow`, `onForegroundWindowChanged`, `syncProfileToForegroundWindow`, `resolveProfileIdForForeground`, `ProfileManager::profileIdForForegroundTitle`, `ProfileForegroundSync` (`ProfileForegroundSync.*`).

## [0.8.329] - 2026-07-25

### Added

- **`AppStutterOperationScope`**: RAII operation phases (`profile.switch`, `trigger.monitor`, `trigger.action`, `run.start`, `hotkey.sync`, `workflow.refresh`, `workflow.engine`) with per-category timing stats in stutter report v2 (`AppStutterProfiler`, `MainWindow`, `WorkflowEngine`).

### Changed

- **`AppStutterProfiler`** report `format_version: 2` — operation summary table, recent `DiagnosticHub` breadcrumbs, flush on crash/hang/critical stall (≥1000 ms); `profiling_enabled` reflects session opt-in (`AppStutterProfiler`).
- **`CrashReporter`**: vectored exception handler + `SIGABRT` for fast-fail / `0xC0000409` buffer-overrun crashes; `%LOCALAPPDATA%` fallback when Qt AppData path unavailable; flushes stutter report before writing crash artifacts (`CrashReporter`).

### Fixed

- Unexpected process exit (`0xC0000409` / BEX64) no longer skipped crash report folder creation when SEH filter alone missed the fault (`CrashReporter` vectored handler).

## [0.8.328] - 2026-07-25

### Added

- **`AppStutterProfiler`**: single unified PIPBONG app stutter diagnostic — 50 ms GUI pulse stall tiers (80/150/300/1000 ms), 500 ms CPU spike sampling, session context from `MainWindow::applyRunUiState`; reports to **`app-stutter/latest.md`** + AppData fallback; enable via **프로그램 설정 → 진단 → 앱 스터터 진단** or `PIPBONG_APP_STUTTER_PROFILE=1` (`AppStutterProfiler`, `ProgramSettings`, `ProgramSettingsDialog`, `scripts/analyze-app-stutter.ps1`, AGENTS.md §8.14, `.cursor/rules/app-stutter-profiling.mdc`).

### Removed

- All prior profilers and outputs: `AppSpikeProfiler`, `ProfileSwitchProfiler`, `FeatureToggleProfiler`, `MultiHoldProfiler`, `WorkflowRunProfiler` / `WorkflowProfileSnapshot`, `PerfTrace`; folders `app-spike/`, `profile-switch/`, `feature-toggle/`, `multi-hold/`, `cursor-stutter/`, `app-profile/`; analyze scripts `analyze-app-spike.ps1`, `analyze-profile-switch.ps1`, `analyze-feature-toggle.ps1`, `analyze-multi-hold.ps1`, `analyze-app-profile.ps1`, `analyze-workflow-profile.ps1`; rules `app-spike-profiling.mdc`, `targeted-profiling-on-bugs.mdc`, `app-profiling.mdc`; program settings keys `profileSwitchProfiling`, `featureToggleProfiling`, `multiHoldProfiling` (legacy `appSpikeProfiling` still read for migration).

## [0.8.327] - 2026-07-25

### Changed

- Profile foreground auto-switch rewritten as a single linear path: `syncProfileToForegroundWindow` → `ProfileForegroundSync::resolve` → immediate `executeProfileSwitch` (removed `requestAutoProfileSwitch`, stability timer queue, and `commitAutoProfileSwitch`); WinEvent primary with 100 ms poll fallback; 80 ms min-interval ping-pong guard only; Alt+Tab and list-drag defer via `m_deferredProfileSwitchId` (`MainWindow`, `ProfileForegroundSync`).

## [0.8.326] - 2026-07-25

### Fixed

- Hold mode feature-list glow now tracks key press/release in real time: optimistic highlight via `m_pendingHoldFeatureStartIds` on hotkey DOWN (sync `refreshFeatureListHoldVisuals` before deferred `startFeatureRun`); pending cleared on UP; prism animation no longer frozen during multi-hold (`setRunAnimationLowCpu` only when `suppressRepeatUi`, not session count alone).

## [0.8.325] - 2026-07-25

### Fixed

- **홀드** mode feature-list running glow now tracks physical key hold only (`holdRunActive`), not lane/engine teardown — glow turns off immediately on hotkey release via lightweight `refreshFeatureListHoldVisuals()` bypassing coalesced `updateRunUiState` debounce (`MainWindow::isFeatureRunHighlighted`, `buildFeatureListRunVisualKinds`, `onHotkeyHoldEnded`, `startFeatureRun`).

## [0.8.324] - 2026-07-25

### Changed

- Multi-hold architecture rewrite: **`HoldKeyTapMultiplexer`** — one shared worker thread multiplexes all hold-mode KeyPress Tap lanes (Q/W/E/R macros) instead of per-session `std::thread` runners; fast-path sessions no longer allocate a `WorkflowEngine` / `QThread` (`HoldKeyTapMultiplexer`, `MainWindow`, `FeatureRunSession`).
- Hold hotkey burst: coalesced feature **start** and **end** flush processes all pending IDs in one event-loop tick (not one-per-tick `singleShot` chains); `applyRunUiState` defers heavy prune/trigger-restore work and stops debounce churn during burst (`MainWindow::flushCoalescedHoldFeatureStarts`, `flushCoalescedHoldFeatureEndFinishes`, `applyRunUiState`).
- Worker fast-repeat UI: multi-session runs coalesce iteration stats via timer only — no per-loop `QMetaObject::invokeMethod` to the GUI thread (`MainWindow::configureWorkerFastRepeat`).

### Removed

- Per-session **`HoldKeyTapRunner`** (`std::thread` per Q/W/E/R hold macro) — superseded by `HoldKeyTapMultiplexer`.

## [0.8.323] - 2026-07-25

### Fixed

- Feature list **기능 편집** no longer opens while the same feature is in an active workflow run (무한 반복 / 홀드 / N회 반복 loop gap): live `MainWindow::isFeatureInActiveWorkflowRun` query instead of debounced cached IDs only; blocked edit shows an informational dialog (`FeatureListPanel::setActiveWorkflowRunQuery`, `editFeatureAt`).
- Double-click to edit no longer races the **▶** run column: run button click is deferred by `QApplication::doubleClickInterval()` and cancelled on double-click (`FeatureListPanel` deferred run timer).
- Feature edit dialog pauses feature-list prism animation for the modal session and double-click edits the clicked row (`FeatureListPanel::editFeatureAt`, `itemDoubleClicked`).
- **기능 편집** holds an explicit `FeatureHotkeyGateScope` for the dialog lifetime (`FeatureEditDialog`).

## [0.8.322] - 2026-07-25

### Fixed

- Main window edge snap (Windows Aero Snap): title-bar drag uses `QWindow::startSystemMove()` instead of manual `move()` during drag; `WM_NCHITTEST` returns `HTCAPTION` over the title drag region (`CustomTitleBar`, `MainWindow::nativeEvent`).

## [0.8.321] - 2026-07-25

### Fixed

- Feature hotkey (toggle + hold) stutter: removed duplicate `syncProfileToForegroundWindow` / `executeProfileSwitch` / `reconcileRunSessionsWithForegroundGate` from `ensureForegroundReadyForFeatureHotkey` and `onHotkeyTriggered`; hotkey `startFeatureRun` skips full profile poll sync and defers foreground-gate reconcile to the next event-loop tick (`MainWindow`).

## [0.8.320] - 2026-07-24

### Added

- **`ProfileForegroundSync`**: unified foreground snapshot capture, profile resolution (process path → title binding with exe verification → default fallback), and tiered auto-switch timing (`ProfileForegroundSync.*`, `MainWindow`).

### Changed

- Profile auto-switch rewritten on a single path: `syncProfileToForegroundWindow` → `commitAutoProfileSwitch` (process match switches immediately when min-interval allows; title/default use 35–50 ms stability instead of 120–800 ms); removed separate `m_pendingDefaultProfileSwitchTimer` and legacy `WM_APP` foreground message; WinEvent primary with 300 ms poll fallback; HWND dedup skips redundant sync when foreground already matches active profile (`MainWindow`).

### Fixed

- Foreground profile resolution strengthened: title substring matches require matching `linkedTargetProcessPath` when configured, reducing false profile hits from unrelated windows (`ProfileForegroundSync`).

## [0.8.319] - 2026-07-24

### Fixed

- Foreground profile auto-switch now reliably falls back to the **default** profile when the focused window matches no linked profile: `resolveProfileIdForForeground` no longer returns empty for titleless/unmatched HWNDs; `syncProfileToForegroundWindow` treats empty resolve as default and commits default fallback via `executeProfileSwitch` after the stable delay (not blocked by multi-hold `requestAutoProfileSwitch` gate); default fallback no longer aborts on empty window title (`MainWindow`).

## [0.8.318] - 2026-07-24

### Fixed

- Hold hotkey release did not stop the feature (v0.8.317 regression): KEYUP always schedules deferred hold-end recheck; recheck keeps polling `GetAsyncKeyState` until key is up or max attempts exhaust while still down — avoids canceling hold-end on stale async state right after release (`HotkeyManager`).

## [0.8.317] - 2026-07-24

### Fixed

- Q/W/E/R simultaneous **홀드** lag: keyboard hold KEYUP defers hold-end up to 8×32 ms rechecks so multi-key rollover ghost releases no longer tear down sessions (`HotkeyManager::scheduleDeferredKeyboardHoldEnd`); hold-key-tap fast path runs coalesced start UI once per session (`holdKeyTapStartUiDone`); profile auto-switch is skipped while two or more repeat/hold sessions are active (`MainWindow::requestAutoProfileSwitch`).

## [0.8.316] - 2026-07-24

### Fixed

- Profile foreground auto-switch felt sluggish: tiered stability (0 ms process-path match, 120 ms title, default fallback) replaces flat 500 ms; min commit interval 150–600 ms by match type; `resolveProfileIdForForeground` upgrades default title hits via foreground exe path (`MainWindow`).

## [0.8.315] - 2026-07-24

### Added

- Always-applied agent rule **explain before fix**: on user bug/lag/crash reports, plain Korean diagnosis (symptom, cause estimate, fix direction) before code changes — `.cursor/rules/explain-before-fix.mdc`, §9.5, `ai-governance.mdc`, `brief-korean-replies.mdc` exception.

## [0.8.314] - 2026-07-24

### Added

- **`HoldKeyTapMultiplexer`**: single worker thread multiplexing all hold-mode KeyPress Tap lanes (Q/W/E/R hold macros) — replaces per-session `HoldKeyTapRunner` threads and skips `WorkflowEngine` for fast-path hold sessions (`HoldKeyTapMultiplexer`, `MainWindow::launchHoldKeyTapRun`).

### Fixed

- Multi-Hold sustained lag (~250 ms stalls every loop interval): `onEngineFinished` now calls `scheduleRepeatIteration` when the hold latch is still down instead of always `finishRunSession` (prevents abandon/relaunch cycle); Hold mode always sets `suppressRepeatUi` on launch; hold hotkey KEYUP ignores transient rollover when `GetAsyncKeyState` still reports the binding down (`HotkeyManager`, `MainWindow`).

## [0.8.313] - 2026-07-24

### Fixed

- Multi-Hold GUI stalls still ~300–360 ms (v0.8.312): hold-burst foreground prep/sync skipped for the whole burst (not only 50 ms); redundant `applySessionCaptureTarget` skipped on subsequent hold launches; hold-end `finishRunSession` and engine-stop teardown drain **one session per event-loop tick**; hold engine `userStopRequested` finish defers to the same queue (`MainWindow`).

## [0.8.312] - 2026-07-24

### Fixed

- Multi-Hold simultaneous start still stalled GUI (v0.8.311 `max_gui_stall_ms` 1250): `onHotkeyHoldStarted` no longer calls `startFeatureRun` synchronously per queued hotkey — `scheduleCoalescedHoldFeatureStart` drains **one feature per event-loop tick**; Hold first-start **workflow clone** deferred to worker `runPrepared`; burst reuses cached capture title / single `applySessionCaptureTarget`; coalesced idle hold-end `finishRunSession`; `abandonSessionEngine` defers prune during burst (`MainWindow`).

## [0.8.311] - 2026-07-24

### Added

- **`MultiHoldProfiler`**: opt-in simultaneous Hold hotkey burst diagnostics — phase timers (`hold_burst_prep_ms`, `hold_start_ui_ms`, `hold_end_cleanup_ms`, `apply_run_ui_ms`, `hold_end_ms`); Korean auto-diagnosis; repo `multi-hold/latest.md` mirror + AppData backup; **프로그램 설정 → 진단 → 홀드 동시 입력 진단** (`program/multiHoldProfiling` or `PIPBONG_MULTI_HOLD_PROFILE=1`); `scripts/analyze-multi-hold.ps1` (AGENTS.md §8.16).

### Changed

- **Hold burst coordinator** (`MainWindow`): `prepareForegroundForHoldBurst` caches foreground prep and capture HWND lookup across simultaneous Hold starts; `scheduleCoalescedHoldStartUi` / `scheduleCoalescedHoldEndCleanup` batch start/end UI; burst-scoped `activateTargetWindow` once per burst; `HoldBurstScope` depth on hold hotkey handlers; `applyRunUiState` defers trigger restore, profile switch flush, and engine prune during burst (`flushDeferredBurstSideEffects` at burst end).
- **`FeatureListPanel`**: `refreshListMutationPolicy` deferred to `endRunStateBatch` when run-state setters run inside `applyRunUiState` batch.

### Fixed

- Multi-Hold simultaneous **start** (Q/W/E/R together) and **end** no longer repeat heavy foreground sync, per-session mouse-lock reconcile, and full feature-list mutation policy on the GUI thread for each session (`MainWindow`, `FeatureListPanel`); block/start run logs suppressed when `sessions >= 2` or hold burst active (`shouldLogSessionDetailsInBurst`).

## [0.8.310] - 2026-07-24

### Fixed

- Multi Hold hotkey release (e.g. Q/W/E/R together) no longer stalls the GUI for seconds: coalesce `updateRunUiState` when multiple run sessions are active (adaptive debounce, ignore `immediate` under load), batch `finishRunSession` UI work (`deferUiUpdate`, suppress per-session toasts and workflow persist), and route hold start/end through `Qt::QueuedConnection` (`MainWindow`).

## [0.8.309] - 2026-07-24

### Fixed

- Feature list **사용** ON/OFF no longer copies the entire `profiles/` tree for Ctrl+Z undo: lightweight snapshot backs up only the active profile `project.json` (`MainWindow::GlobalUiSnapshotScope::ActiveProjectJsonOnly`, `createActiveProjectJsonSnapshot`, `restoreActiveProjectJsonSnapshot`); undo/redo chains preserve the same scope; `FeatureToggleProfiler` phase `undo_copy_project_json`.

## [0.8.308] - 2026-07-24

### Added

- Program-wide **settings and edit dialog** layout policy: `.cursor/rules/settings-edit-dialog-layout.mdc`, AGENTS.md §8.13 group tables; shared `UiSettingsLayout.h` helpers (`addSettingsGroup`, `addGroupCheck`, `applyOptionToolTip`).

### Changed

- **기능 편집** dialog reorganized into six category `QGroupBox` sections with scroll area (`FeatureEditDialog`).
- **프로필 편집** grouped into **프로필** / **대상 창** sections; per-row `HintLabel` walls replaced with tooltips (`ProfileEditDialog`).
- **키보드** block editor grouped into **키 입력** / **조합키** (`KeyPressEditor`); **딜레이** block editor uses **대기 시간** group (`WaitEditor`).
- **프로그램 설정** uses shared `UiSettingsLayout` helpers (layout unchanged); `program-settings-dialog.mdc` points at the general policy rule.

## [0.8.307] - 2026-07-24

### Added

- **`FeatureToggleProfiler`**: opt-in feature list **사용** ON/OFF toggle diagnostics — phase timers (`undo_snapshot`, `undo_copy_profiles`, `set_enabled`, `configure_row`, `feature_enabled_handler`, `hotkeys_sync` + `HotkeyManager` sub-phases, `project_modified_handler`); Korean **Auto diagnosis**; repo `feature-toggle/latest.md` mirror + AppData backup; **프로그램 설정 → 진단 → 기능 사용 토글 진단** toggle (`program/featureToggleProfiling` or `PIPBONG_FEATURE_TOGGLE_PROFILE=1`); `scripts/analyze-feature-toggle.ps1` (AGENTS.md §8.16).

### Changed

- `HotkeyManager::syncFromProject` accepts optional phase callback for `hotkeys_fingerprint_skip` / `hotkeys_unregister` / `hotkeys_register` timing (`MainWindow::syncHotkeys` forwards to `FeatureToggleProfiler` during toggle).

## [0.8.306] - 2026-07-24

### Added

- **`ProfileSwitchProfiler`** manual/auto mode (`beginSwitch(..., mode)`), sub-phase timers on profile load (`load_settings`, `json_deserialize`, `workflow_refresh`, `sync_hotkeys`, …), Korean **Auto diagnosis** with slowest-phase hint; repo `profile-switch/latest.md` mirror + AppData backup; **프로그램 설정 → 진단 → 프로필 전환 진단** toggle (`ProfileSwitchProfiler`, `MainWindow`, `ProgramSettingsDialog`, `scripts/analyze-profile-switch.ps1`).

### Fixed

- Profile switch pipeline now restores persisted trigger sessions after clearing `m_profileSwitchPipelineActive` (was no-op while the pipeline flag was still set) (`MainWindow::completeProfileSwitchPipeline`).

## [0.8.305] - 2026-07-24

### Added

- **`ProfileSwitchProfiler`**: opt-in profile auto-switch pipeline diagnostics — phase timers (request→stable→sessions stop→load→trigger restore), ping-pong counter; `program/profileSwitchProfiling` or `PIPBONG_PROFILE_SWITCH_PROFILE=1`; report `%LOCALAPPDATA%/PIPBONG/PIPBONG/profile-switch/latest.md`; `scripts/analyze-profile-switch.ps1` (AGENTS.md §8.16–§8.17).

### Changed

- Profile auto-switch uses a single coordinator: `requestAutoProfileSwitch` with 500 ms foreground stability + 800 ms min commit interval; removed duplicate `switchToForegroundLinkedProfileIfNeeded(true)` on the same foreground tick (`MainWindow`).
- Profile switch pipeline is chunked on the GUI thread: stop sessions → `setActiveProfile` → deferred `loadActiveProfile` (no immediate trigger restore) → deferred `restorePersistedTriggerSessions` + `finishForegroundSessionGate` (`executeProfileSwitch`, `completeProfileSwitchPipeline`).
- `abandonSessionEngine` and profile-switch session stop use `schedulePruneAbandonedEngines` only — no synchronous `pruneAbandonedEngines` on the hot path (`MainWindow`).
- `scheduleWorkerFastRepeatUiFlush` marshaled to the GUI thread via `Qt::QueuedConnection` (`configureWorkerFastRepeat`).
- Profile/feature list DnD disabled during switch; auto-switch defers while a list drag is active (`ReorderableListWidget`, `FeatureListPanel::setListDragEnabled`, `setProfileSwitchUiLocked`).

### Fixed

- Profile auto-switch ping-pong (e.g. LOL launcher↔client) no longer double-commits from parallel foreground paths; reentrancy blocked during switch pipeline (`m_profileSwitchPipelineActive`, guarded `finishForegroundSessionGate` / `restorePersistedTriggerSessions`).
- Worker-thread `QTimer` warnings from fast-repeat UI flush (`startTimer: Timers cannot be started from another thread`) — flush scheduled on GUI thread only.

## [0.8.304] - 2026-07-24

### Added

- **Targeted profiling on bugs/spikes** (§8.16): when a lag/bug points at a specific subsystem, agents must add opt-in narrow profiling for that area in the **same task** (measure → fix → re-measure); catalog + layering with §8.14 `AppSpikeProfiler` (`.cursor/rules/targeted-profiling-on-bugs.mdc`, AGENTS.md §9.5).

## [0.8.303] - 2026-07-24

### Changed

- Agent default: plain Korean, maximally brief user replies (no jargon in chat); `app-spike` readout uses 6-bullet template (`brief-korean-replies.mdc`, `app-spike-profiling.mdc`, AGENTS.md §9.5).

## [0.8.302] - 2026-07-24

### Added

- **`AppSpikeProfiler`**: opt-in PIPBONG app lag diagnostics — 50 ms GUI pulse stall detection (80/150/300/1000 ms tiers), 500 ms background CPU spike sampling (`SystemCpuSampler`, `ProcessCpuSampler`, `CpuSpikeDetector`); session context from `MainWindow::applyRunUiState`; reports to **`app-spike/latest.md`** + AppData fallback; enable via **프로그램 설정 → 진단 → 앱 스파이크 진단** or `PIPBONG_APP_SPIKE_PROFILE=1` (`AppSpikeProfiler`, `ProgramSettings`, `ProgramSettingsDialog`, `scripts/analyze-app-spike.ps1`, AGENTS.md §8.14, `.cursor/rules/app-spike-profiling.mdc`).

### Removed

- **`CursorStutterProfiler`** / **`cursor-stutter/`** cursor-position sampler and per-hook instrumentation (`SetCursorPos`, keyboard hook timing, QWER correlation); replaced by app spike profiling (`InputSimulator`, `HotkeyManager`, `UserInputInterruptMonitor`, `MouseCenterLock`); `scripts/analyze-cursor-stutter.ps1`, `.cursor/rules/cursor-stutter-profiling.mdc`.

## [0.8.301] - 2026-07-24

### Fixed

- Long-session multi-Hold UI lag (v0.8.300 follow-up): fast-repeat loop logs are fully suppressed when two or more Hold/repeat sessions run together; multi-session flush interval scales 100–160 ms; workflow loop-timing title updates skip when multiple sessions are active; fast-repeat flush no longer forces immediate `updateRunUiState` (`MainWindow`).
- **커서 스터터 진단** long-session overhead when enabled: sampler interval 4 ms → 12 ms; sampler-originated cursor jumps are counter-only (no event rows or correlate scans); report event tail capped at 2000 rows (`CursorStutterProfiler`).

## [0.8.300] - 2026-07-24

### Fixed

- Concurrent Hold/repeat feature sessions (e.g. LOL Q/W/E/R held together) no longer stall the PIPBONG UI: worker fast-repeat UI flushes are batched on an 80 ms timer across all sessions; `updateRunUiState` debounces when two or more sessions are active; feature-list run-state updates repaint once per batch; prism row animation pauses with multiple concurrent sessions; loop logs for non-displayed features are suppressed/throttled during multi-session fast repeat; workflow worker skips crash breadcrumbs and heartbeat on suppressed repeat iterations (`MainWindow`, `FeatureListPanel`, `WorkflowEngine`).

## [0.8.299] - 2026-07-24

### Fixed

- **커서 스터터 진단** caused severe UI lag / Not Responding: sampler no longer runs by default (`program/cursorStutterProfiling` default **OFF**); removed Hold Q/W/E/R `hold_end` and periodic 30 s disk flush; report write is async; foreground window cached (no per-jump `OpenProcess`); sampler micro-jumps count-only; sampler cursor jumps <24 px count-only unless mouse lock active (`CursorStutterProfiler`, `MainWindow`, `ProgramSettings`, `main.cpp`).

## [0.8.298] - 2026-07-24

### Removed

- Obsolete **`app-profile/`** folder and local `latest.md` / `trace.json` logs (legacy workflow profiler output, superseded by **`cursor-stutter/`**); dropped `.gitignore` entries for `app-profile/` and `workflow-profile/`.

## [0.8.297] - 2026-07-24

### Added

- **`CursorStutterProfiler`**: records Win32 foreground focus window (title, HWND, exe) on focus change (`foreground_focus`), appends `fg=...` to cursor jumps / Hold / hook events, and writes `foreground_at_end` in report header (`CursorStutterProfiler`).

## [0.8.296] - 2026-07-24

### Changed

- **`CursorStutterProfiler`**: sampler **always runs** (jump detection no longer gated on setting); default **커서 스터터 진단** ON; detects micro-jumps (3–7 px), snap-back, sampler overrun; `hold_feature` events for Hold mode feature names; reports written to repo **`cursor-stutter/latest.md`** and **`%LOCALAPPDATA%/PIPBONG/PIPBONG/cursor-stutter/latest.md`**; periodic 30 s flush + Hold Q/W/E/R end flush; repo root walk-up + `qWarning` on write failure (`CursorStutterProfiler`, `MainWindow`, `ProgramSettings`, `scripts/analyze-cursor-stutter.ps1`, AGENTS.md §8.14).

## [0.8.295] - 2026-07-24

### Added

- **`CursorStutterProfiler`**: cursor jump / stutter diagnostics — 4 ms `GetCursorPos` sampler, `SetCursorPos`/`ClipCursor`/mouse-lock hook snap/keyboard-hook timing, QWER physical vs synthetic correlation; output **`cursor-stutter/latest.md`** on shutdown; enable via **프로그램 설정 → 진단 → 커서 스터터 진단** or `PIPBONG_CURSOR_STUTTER_PROFILE=1` (`CursorStutterProfiler`, `MouseCenterLock`, `InputSimulator`, `HotkeyManager`, `UserInputInterruptMonitor`, `scripts/analyze-cursor-stutter.ps1`, AGENTS.md §8.14, `.cursor/rules/cursor-stutter-profiling.mdc`).

### Changed

- Documented Alt+Tab foreground sync + feature hotkey latch fix (verified v0.8.294): AGENTS.md §8.15, §9.6 오답노트, `.cursor/rules/alt-tab-hotkey-foreground.mdc`, §13 pointer.

### Removed

- App-wide **`WorkflowRunProfiler`** / **`WorkflowProfileSnapshot`** / **`PerfTrace`**, `app-profile/` output, `program/workflowRunProfiling` + depth settings, `scripts/analyze-app-profile.ps1`, `.cursor/rules/app-profiling.mdc`.

## [0.8.294] - 2026-07-24

### Fixed

- Alt+Tab away and back to the linked main target no longer leaves feature hotkeys dead until PIPBONG is focused once: low-level hook toggle/mouse latch state resets on Alt release and on foreground return to a linked target HWND; deferred profile switch flushes on Alt release; hotkey handlers force profile/capture resync via `ensureForegroundReadyForFeatureHotkey` (`HotkeyManager::resetHookLatchState`, `MainWindow`).

## [0.8.293] - 2026-07-24

### Fixed

- Foreground sync no longer requires activating PIPBONG once: Win32 `EVENT_SYSTEM_FOREGROUND` delivers via `QMetaObject::invokeMethod` → `onForegroundWindowChanged` (not `PostMessageW` alone); empty-caption games (e.g. LOL client) resolve profile and capture HWND via foreground **process path** (`profileIdForForegroundHwnd`, `healLinkedTargetProcessPathFromForeground`); `switchToForegroundLinkedProfileIfNeeded` and `syncProfileToForegroundWindow` no longer bail on blank `GetWindowTextW`; foreground sync is not gated on `FeatureHotkeyGate` (`MainWindow`).

## [0.8.292] - 2026-07-24

### Fixed

- Foreground-linked capture no longer requires a PIPBONG focus detour: profile auto-switch binds capture **after** `switchToProfile` (not before on the stale profile); new `adoptForegroundLinkedCaptureIfMatched` uses foreground HWND **process path** (then scoped title/HWND) to set main vs sub capture; removed `runForegroundGateActive` title→profileId default rejection after `foregroundProfileMatchesActive` already passed; `linkedCaptureBlockedByForeground` skips when `profileMainOrSubForegroundActive`; dropped premature `reconcileRunSessionsWithForegroundGate` at the start of `syncProfileToForegroundWindow` (`MainWindow`).

## [0.8.291] - 2026-07-24

### Fixed

- Target detail panel tracks linked main/sub foreground continuously: `rememberProfileLinkedForeground` stores the last profile-linked HWND on every foreground sync; `resolveTargetDetailDisplayHwnd` uses foreground HWND/process classification, foreground hint, and last-linked HWND when PIPBONG is focused; `finishForegroundSessionGate` refreshes the panel immediately on focus change (`MainWindow`, `ScreenCapture::foregroundHintWindow`).

## [0.8.290] - 2026-07-24

### Fixed

- Target detail panel no longer shows the main binding as **미실행** when the sub-target window is focused or the only visible linked window: `updateTargetWindowDetails` resolves display HWND via foreground HWND/process disambiguation and visible sub-window fallback even while trigger sessions own capture (`MainWindow::resolveTargetDetailDisplayHwnd`, `TargetWindowDetailPanel` stored-binding sub badge).

## [0.8.289] - 2026-07-24

### Fixed

- Alt+Tab away from the linked target and back no longer leaves features/hotkeys dead until PIPBONG is focused: foreground sync now resumes gated sessions **after** HWND/profile/capture binding is refreshed (`MainWindow::finishForegroundSessionGate`, `syncProfileToForegroundWindow`); deferred linked-profile switch flushes when Alt is released; Alt+Tab with the active profile still refreshes capture binding; foreground HWND hint TTL extended to 3 s (`ScreenCapture`).

## [0.8.288] - 2026-07-23

### Changed

- Concurrent Hold key taps: `SendInput` serialized across workflow worker threads via global mutex so multiple features (e.g. Q/W/E/R) do not stall the shared Windows input queue (`InputSimulator::sendInputs`).
- Workflow run profiler standard depth: omit per-iteration `loop_begin`/`loop_end`/`block_end` event logs and aggregate `synthetic_key` timing instead of per-tap events; spike events still recorded (`WorkflowRunProfiler`, `InputSimulator::sendKey`).
- `timeBeginPeriod(1)` uses a process-wide refcount so multiple concurrent `WorkflowEngine` workers do not stack high-resolution timer periods (`WorkflowEngine`).

## [0.8.287] - 2026-07-23

### Fixed

- **사용자 입력 시 완전 정지** no longer treats workflow **키보드**/**마우스** block injections as physical input: `ExecutionContext` keeps a 300 ms post-injection suppress window after synthetic key/mouse DOWN/UP (fixes KeyPress Tap race where `GetKeyboardState` still showed the key after `noteSyntheticKeyUp`); `UserInputInterruptMonitor` uses `shouldSuppressUserInputInterrupt` for keyboard and mouse polls (`ExecutionContext`, `UserInputInterruptMonitor`).

### Changed

- Workflow profiler logs `user_input_interrupt` at **standard** depth when interrupt actually fires (`WorkflowRunProfiler`, `UserInputInterruptMonitor`).

## [0.8.286] - 2026-07-23

### Changed

- Workflow block list **요약** for **마우스** blocks with Ctrl/Alt/Shift modifiers shows the modifier prefix (e.g. `Ctrl+Shift+클릭·직전`) via `ClickBlock::listDetailSummary` (`ClickBlock`).

## [0.8.285] - 2026-07-23

### Fixed

- Main window group-box titles (프로필, 기능 목록, 대상 창) no longer overlap list/content below: increased `margin-top` / `padding-top` on flat `QGroupBox` styles (`MainWindow`, `FeatureListPanel`).
- Target window detail panel: title and status badges elide on narrow widths; density layout thresholds tuned so HWND/process/metadata lines do not collide (`TargetWindowDetailPanel`).
- Workflow status breadcrumb (프로필 › 기능 › 동작 방식): profile and feature labels elide on resize with full-name tooltips (`WorkflowRunStatusBar`).
- Feature list and workflow block list column headers use shared `drawElidedCellText` so long labels (e.g. **기준/감지**) truncate instead of overlapping neighbors (`ListColumnHeaderWidget`, `FeatureListPanel`, `BlockListWidget`).

## [0.8.284] - 2026-07-23

### Changed

- Splitter pane drag hit zone widened from 12 px to 18 px (`UiResizeHandle::kSplitterHandleWidthPx`, `configureSplitter`, global `QSplitter::handle` stylesheet in `UiHoverFeedback`).

## [0.8.283] - 2026-07-23

### Changed

- Main window UI simplified: removed nested panel borders and excess padding on profile/feature list, workflow status bar, target-window detail, log panel, and bottom toolbar; flatter group boxes and tool buttons (`MainWindow`, `FeatureListPanel`, `WorkflowEditorPanel`, `WorkflowRunStatusBar`, `TargetWindowDetailPanel`, `LogPanelWidget`).
- Profile list rows and run-mode chips use fill/hover only (no per-row card stroke); feature-list row separators softened (`ProfileListWidget`, `FeatureRunModeTheme`, `FeatureListPanel`).
- Title bar height reduced (42→36 px) with tighter menu/button padding (`CustomTitleBar`).
- Splitter handles are transparent until hover (12 px hit zone unchanged) (`UiHoverFeedback`).

## [0.8.282] - 2026-07-23

### Fixed

- Frameless main window edge resize: `WM_NCHITTEST` now handles both `windows_generic_MSG` and `windows_dispatch_MSG`; restore `WS_THICKFRAME` on first show so border drag resize works on Windows (`MainWindow`).
- Splitter pane drag resize (profile / feature list / workflow / log / target / library / block-list splits): global stylesheet now sets explicit `QSplitter::handle` width/height (hover-only rule had collapsed handles and ignored `setHandleWidth`) (`UiHoverFeedback`, `UiResizeHandle`).

## [0.8.281] - 2026-07-23

### Fixed

- Hold-mode runs no longer install a second `WH_KEYBOARD_LL` hook for **사용자 입력 시 정지/일시정지** — keyboard interrupt uses `GetKeyboardState` polling (with PIPBONG synthetic-key filtering) only for non-Hold modes; Hold sessions poll mouse buttons only (`UserInputInterruptMonitor`, `MainWindow::syncUserInputInterruptForSession`).
- Fast Hold/repeat loops pause feature-list prism row animation to reduce UI-thread repaint load during `suppressRepeatUi` (`FeatureListPanel::setRunAnimationLowCpu`, `MainWindow`).
- `flushWorkerFastRepeatUi` skips early-loop mouse-lock sync when the feature has no mouse-lock options configured (`MainWindow`).

### Changed

- Non-fast-repeat workflow worker threads no longer raise `timeBeginPeriod(1)` by default (`WorkflowEngine`).

## [0.8.280] - 2026-07-23

### Fixed

- Hold/repeat runs no longer install a global low-level mouse hook for **사용자 입력 시 정지/일시정지** — mouse-button interrupt uses 32 ms `GetAsyncKeyState` polling instead, so physical mouse movement is not processed on every `WM_MOUSEMOVE` through an extra `WH_MOUSE_LL` chain (`UserInputInterruptMonitor`).
- Workflow worker threads only raise `timeBeginPeriod(1)` during zero-delay fast-repeat loops; sessions with a loop interval (e.g. Hold 50–80 ms) no longer force 1 ms system timer resolution for the whole run (`WorkflowEngine`).

## [0.8.279] - 2026-07-23

### Fixed

- LoL-style launcher→game transition: feature hotkeys no longer require focusing PIPBONG once first — same-profile foreground changes re-sync capture HWND/title via `syncEffectiveTargetWindowTitleToCapture`; foreground profile/hotkey gates and scoped-target polls use process-path-aware HWND disambiguation (`MainWindow::activeProfileForegroundBindingMatches`, `profileMainOrSubForegroundActive`, `scopedTargetForegroundActive`, `foregroundMatchesScoped*`, `resolveAutoRunCaptureTargetTitleW`, `findVisibleTopLevelWindowHwnd`).

## [0.8.278] - 2026-07-23

### Fixed

- LoL-style main/sub HWND cache no longer pins the launcher after the in-game client starts: `findTargetWindow` validates linked exe path when set, main-title lookup no longer falls back to sub, profile foreground sync records hints and invalidates cache instead of pinning foreground HWND (`ScreenCapture`, `MainWindow`).
- Feature run / hotkey start resolves capture HWND via process-path-aware `findVisibleWindowMatchingTitle` instead of title-only `hasVisibleWindowMatchingTitle` (`MainWindow::startFeatureRun`, `refreshSessionCaptureTarget`).
- Auto capture target title falls back to a visible main (then sub) window by exe path when the in-game title does not match title bindings (`MainWindow::resolveAutoRunCaptureTargetTitleW`, `syncEffectiveTargetWindowTitleToCapture`).
- Scoped foreground poll gate (`requireScopedTargetForeground` + MainOnly/SubOnly) applies even when **run without target window** is enabled (`MainWindow::applyFeatureRunPoliciesToContext`).

## [0.8.277] - 2026-07-23

### Changed

- Trigger monitor ImageFind polls **yield** while another feature is in an active capture burst (hold/repeat/trigger action); `SessionRunPolicy::isCapturingWorkflowBurst` excludes trigger **Monitoring** (`SessionRunPolicy`, `ExecutionContext`, `ImageFindBlock`, `MainWindow`).
- `capture_imagefind` profiling events are **sampled** at standard (1/50) and detailed (1/10) depth instead of every poll (`WorkflowRunProfiler::shouldRecordCaptureImageFind`).
- ImageFind screen capture is **serialized** via a global mutex so concurrent trigger monitors and hold loops do not BitBlt in parallel (`ScreenCapture`).

### Fixed

- Trigger **감시** no longer ends permanently when the monitor engine stops without user stop (e.g. foreground gate / transient stop): `handleTriggerEngineFinished` restarts monitoring when `repeatSession` remains armed (`MainWindow`).
- **`run_without_target`** profiles no longer apply scoped foreground poll gate (`requireScopedTargetForeground` + MainOnly/SubOnly) — avoids idle polling when no HWND binding is required (`MainWindow::applyFeatureRunPoliciesToContext`).

## [0.8.276] - 2026-07-22

### Changed

- App profiling output folder **`workflow-profile/`** → **`app-profile/`**; **single** `latest.md` + `trace.json` (no `sessions/` archive); disk flush skipped on `preempted_by_new_session` so short preempts do not overwrite the log (`WorkflowRunProfiler`, `.gitignore`, `analyze-app-profile.ps1`, `.cursor/rules/app-profiling.mdc`).

## [0.8.275] - 2026-07-22

### Added

- **Workflow profiling ultimate tier** (Markdown v5): `program/workflowRunProfilingDepth` **standard** / **detailed** / **ultra** in **프로그램 설정 → 진단**; **Profile settings** snapshot at `session_begin` (main/sub target, capture mode, pin-center, run-without-target, …); `imagefind_poll` per attempt with `cap_us`/`match_us`/confidence (depth-filtered); `user_physical_key`/`user_physical_mouse` vs `synthetic_mouse_click`/`synthetic_key`; `foreground_change` timeline; `loop=` correlation on feature-session events; Chrome Trace **`workflow-profile/trace.json`** (`WorkflowRunProfiler`, `WorkflowProfileSnapshot`, `ImageFindBlock`, `UserInputInterruptMonitor`, `InputSimulator`, `MainWindow`).

### Changed

- Profiling report format `pipbong-app-profile` v4 → v5; trigger phase aggregate table + foreground sample section; auto diagnosis covers physical input, ImageFind poll count, foreground changes.

## [0.8.274] - 2026-07-22

### Added

- **Workflow profile auto-context** (`WorkflowProfileSnapshot`, `WorkflowRunProfiler` v4): at feature `session_begin`, report embeds **Feature settings**, **Workflow blocks** (Wait ms, Click target/count, ImageFind poll/threshold/templates, …), **Block execution (measured)** aggregates, and Korean **Auto diagnosis** — no manual workflow description from the user; `session_start_source` (`ui`/`hotkey`/`restore`); trigger phase events `trigger_monitor_start` / `trigger_action_start` / `trigger_cooldown_start` (`MainWindow`).

### Changed

- `analyze-workflow-profile.ps1` prints frontmatter + **Auto diagnosis** section before percentiles; format `pipbong-app-profile` v4.

### Fixed

- Preempted feature session overwrote next session metrics — `resetFeatureSessionMetrics` on session preemption (`WorkflowRunProfiler`).

## [0.8.273] - 2026-07-22

### Added

- **App-wide microsecond profiling** (`WorkflowRunProfiler` v3): records from app launch until shutdown — profile switch, auto-save, package seal, hotkey dispatch, ImageFind capture, `PerfTrace` UI paths, plus existing workflow loop/click metrics; Markdown **Event series** table aggregates all event types; env `PIPBONG_APP_PROFILE=1` alias.

### Changed

- **프로그램 설정 → 진단** label **앱 전체 초정밀 프로파일링**; log format `pipbong-app-profile` v3; feature session end writes incremental archive without clearing the app trace buffer.

### Fixed

- Workflow `block_end` log showed empty `type=` — dangling `c_str()` on temporary `blockTypeToString` result (`WorkflowEngine`).

## [0.8.272] - 2026-07-22

### Changed

- Workflow run profiling logs write to **repo root** `workflow-profile/latest.md` (+ `workflow-profile/sessions/`) instead of `%LOCALAPPDATA%`; repo detected by walking up from exe/cwd to `CMakeLists.txt` (`PIPBONG_REPO_ROOT` override); `workflow-profile/*` gitignored; `analyze-workflow-profile.ps1` defaults to repo path (`WorkflowRunProfiler`, `.gitignore`, docs).

## [0.8.271] - 2026-07-22

### Fixed

- Workflow run profiling log not written on session end when `g_enabled` was stale: `endSession` always flushes an active session; `reloadEnabledFromSettings()` runs at app startup; `beginSession` moves to `startFeatureRun` so deferred/scoped launches still record; write failures log via `qWarning` (`WorkflowRunProfiler`, `MainWindow`, `main.cpp`).

## [0.8.270] - 2026-07-22

### Changed

- Workflow run profiling output is Markdown v2: `workflow-profile/latest.md` (+ `sessions/session_*.md` archive) with YAML frontmatter, summary/spike tables, and fenced TSV event log for AI analysis (`WorkflowRunProfiler`, `scripts/analyze-workflow-profile.ps1`, `ProgramSettingsDialog` hint).

## [0.8.269] - 2026-07-22

### Added

- **Workflow run profiling** (`WorkflowRunProfiler`): microsecond log per feature session to repo-root `workflow-profile/latest.md`; enable via **프로그램 설정 → 진단** or `PIPBONG_WORKFLOW_PROFILE=1`; analysis helper `scripts/analyze-workflow-profile.ps1`; handover §8.14 + `.cursor/rules/workflow-run-profiling.mdc`.

## [0.8.268] - 2026-07-22

### Fixed

- Workflow block list row reorder drag no longer crashes with `EXCEPTION_STACK_OVERFLOW`: skip **기준/감지** `setCursor`/`unsetCursor` while the left mouse button is held (re-entrant cursor events during drag); use guarded `syncScoreColumnResizeCursor` instead of `unsetCursor` (`BlockListWidget`).

## [0.8.267] - 2026-07-22

### Fixed

- Workflow block list **기준/감지** threshold horizontal drag works again: restored viewport `eventFilter` handling (v0.8.264 `viewportEvent` path never received presses on Windows); score column still omits `ItemIsDragEnabled` so row reorder does not start (`BlockListWidget`).

## [0.8.266] - 2026-07-22

### Changed

- Template resolution compensation (no block **멀티 스케일**): single `matchTemplate` at the frame-size **estimated scale** only — no ±4% band or multi-step sweep (`TemplateCaptureMetadata::matchOptionsForTemplate`); block **멀티 스케일** still scales the user band by the estimate.

## [0.8.265] - 2026-07-22

### Changed

- Template resolution compensation uses a **narrow ±4% band** around the estimated scale (3 steps) instead of ±28% (13 steps); peak search tries the estimated scale first and exits early on hit (`TemplateCaptureMetadata`, `ImageMatcher::scaleFactors`, `findPeakAcrossCachedScales`).
- Large search ROIs use **pyramid coarse-to-fine** matching: half-resolution pass then full-resolution refine in a local window (`ImageMatcher::findPeakAtScale`).

## [0.8.264] - 2026-07-22

### Fixed

- Workflow block list **기준/감지** threshold horizontal drag no longer starts row reorder or freezes the UI: score column items omit `ItemIsDragEnabled`; threshold input handled in `viewportEvent` before QAbstractItemView drag; `indexAt`/`visualRect` hit test; stale row-drag visuals cleared on threshold press (`BlockListWidget`).

## [0.8.263] - 2026-07-22

### Changed

- Template resolution compensation uses DWM **frame** size (same coordinate system as BitBlt haystack/ROI), not client rect; capture metadata stores `targetFrameWidth/Height` (`TemplateCaptureMetadata`, `ImageFindEditor`, `ImageFindBlock::currentTargetFrameSize`).
- When capture vs live frame size differs, auto template-scale search spans ±28% around the estimated scale (13 log steps) instead of haystack warp or ±3% band (`TemplateCaptureMetadata::matchOptionsForTemplate`, `ImageMatcher`).

### Fixed

- Resolution-only scale drift (~1.00 → ~0.62): client-vs-frame mismatch and too-narrow scale band; reverted haystack normalization (v0.8.262) in favor of wide template-scale sweep on raw haystack.

## [0.8.262] - 2026-07-22

### Changed

- Template matching resolution compensation: haystack is warped to capture client resolution before `matchTemplate` (native template at 1.0×); match coordinates remap to the live haystack. Per-axis scale (not template resize ±3%). Block **멀티 스케일** uses log-spaced template scales in capture space after normalize (`ImageMatcher`, `TemplateCaptureMetadata`, `MatchOptions::haystackNormalize`).

### Fixed

- Resolution-only scale drift (e.g. confidence ~1.00 → ~0.60 when only window size changed): removed forced `multiScale` ±3% template resize for capture metadata compensation (`TemplateCaptureMetadata::matchOptionsForTemplate`).

## [0.8.261] - 2026-07-22

### Fixed

- Workflow block list **기준/감지** threshold horizontal drag no longer starts row reorder drag or freezes the UI: score-column press grabs the mouse, suspends `InternalMove`, blocks `startDrag` while adjusting, and uses app-level move/release handling (`BlockListWidget`).

## [0.8.260] - 2026-07-22

### Added

- Workflow block list **요약** for **템플릿 매칭** blocks shows live template scan scale (e.g. **스케일 97–103%**) from capture metadata vs current target client size and block multi-scale settings (`ImageFindBlock::listDetailSummaryForProject`, `WorkflowEditorPanel`).

### Changed

- Target window client-size poll refreshes workflow block-list summaries when resolution changes so ImageFind scale labels stay current (`MainWindow::updateTargetWindowDetails`).

## [0.8.259] - 2026-07-22

### Fixed

- ImageFind with no 탐색 ROI now searches the full target window again: `normalizeImageFindSearchArea` falls back `CustomRegion` → `TargetWindow` when `customRegionsWindowPercent` is empty; `physicalCustomPollRegions` validates resolved regions and defaults to full-target poll; `ImageFindBlock::reconcileSearchArea()` on load/save/editor apply (`ImageFindBlock`, `ImageFindEditor`).

## [0.8.258] - 2026-07-22

### Fixed

- ImageFind template preview metadata under the thumbnail no longer clips: explicit two-line capture/scale text (`캡처 WxH\n→ WxH (N%)`), fixed column width, line-count-based minimum height, and taller template list row (`ImageFindEditor`).

## [0.8.257] - 2026-07-22

### Fixed

- **대상 창** detail panel (창 영역 / 클라이언트 / 모니터) now refreshes live while the linked target window is resized — 250 ms poll via `m_targetWindowDetailRefreshTimer` calling `updateTargetWindowDetails()` (`MainWindow`); `TargetWindowDetailPanel::showDetails` skips redundant repaints when geometry is unchanged.

## [0.8.256] - 2026-07-22

### Fixed

- Block editor **확인** crash (`EXCEPTION_ACCESS_VIOLATION` read `0x108`) when profile auto-switch or feature deselection cleared `WorkflowEditorPanel::m_feature` during `BlockEditorDialog::exec()`: re-validate feature id and row bounds after the dialog closes; defer foreground profile auto-switch while any edit dialog is open (`WorkflowEditorPanel::editBlockAt`, `addBlockOfType`, `MainWindow::syncProfileToForegroundWindow`).
- Workflow block list rebuild clears stale loop-region header cell widgets before repopulating rows (`BlockListWidget::rebuildTableRows`).
- ImageFind template nickname inline edit commits before block editor **확인** applies (`ImageFindEditor::commitPendingTemplateNicknameEdit`).

## [0.8.255] - 2026-07-22

### Added

- ImageFind template list shows `#N·자동|흑백|컬러` labels instead of filenames; optional per-template nicknames via F2 inline edit, persisted as JSON `templateLabels` (`ImageFindBlock`, `ImageFindEditor`).
- Workflow block list **요약** column includes template nicknames/numbered labels via `ImageFindBlock::listDetailSummary`.

### Changed

- ImageFind thumbnail metadata compacted to two lines (`WxH px`, `캡처 → 현재 (scale%)`); `.capture.json` path moved to tooltip (`ImageFindEditor`).
- Live target client size polling uses `ScreenCapture::queryLiveTargetClientSize` (foreground title match + DWM fallback) at 200 ms while the block editor is open (`BlockEditorDialog`, `ImageFindEditor`).

## [0.8.254] - 2026-07-22

### Added

- ImageFind block editor thumbnail panel shows capture-time target client resolution and `.capture.json` path, live current client size, and computed match search scale % (`ImageFindEditor`, `TemplateCaptureMetadata`).

### Changed

- Target window HWND cache is invalidated on each ImageFind poll and in the template editor so in-game client resolution changes are picked up sooner (`ScreenCapture::invalidateTargetWindowCache`, `ExecutionContext::refreshTargetWindowHandle`, `ImageFindBlock`).

### Fixed

- Workflow block list execution highlight: drag-source dimming used table row index vs block row index; Hold hotkey deferred UI clear wiped active step highlight after run start (`BlockListWidget::updateDragSourceVisuals`, `MainWindow::deferHoldSessionUiAfterStart`).

## [0.8.253] - 2026-07-22

### Fixed

- Workflow block list drag-reorder no longer leaves a dashed drag-slot ghost after fast consecutive drops: `dismissTransientDragChrome` tears down slot placeholders and settle overlays; `BlockListWidget::clearInternalDragVisuals` resets internal drag state before table rebuild; placeholder tracks scroll during drag (`ListDragVisuals`, `BlockListWidget`).

## [0.8.252] - 2026-07-22

### Added

- Template capture saves target-window client resolution beside each PNG as `{template}.capture.json`; workflow and match-test matching apply a live resolution ratio to template scale each poll (`TemplateCaptureMetadata`, `ImageFindEditor`, `ImageFindBlock`, `ImageMatcher::referenceScale`).

### Changed

- Workflow block list **동작** summary shows **ROI 전체화면** when no custom search ROI is configured (`ImageFindBlock::listDetailSummary`).
- Feature library template copy includes optional `.capture.json` resolution sidecar (`FeatureLibraryManager`).

## [0.8.251] - 2026-07-22

### Fixed

- Trigger mode **감시** armed state (`triggerArmedFeatureIds`) no longer cleared after app shutdown or bulk `stopAllSessions` when the workflow engine stops asynchronously: only `FeatureRunSession::disarmPersistedTrigger` (explicit user stop / user-input stop) writes disarm — not `userStopRequested` alone from teardown (`FeatureRunSession`, `MainWindow::stopFeatureRun`, `finishRunSession`, `onUserInputInterrupt`).
- Persisted trigger **감시** without a live session (restore defer, gate wait, monitor failure) keeps **◎** in the feature list and schedules `restorePersistedTriggerSessions`; **감시** chrome also shows while waiting for scoped-target foreground (`MainWindow::updateRunUiState`).

## [0.8.250] - 2026-07-22

### Fixed

- Alt+Tab / rapid profile-target focus: linked-profile auto-switch is immediate (removed 800 ms linked-to-linked throttle); active-profile HWND bind runs even while Alt is held; `switchToForegroundLinkedProfileIfNeeded` forces sync before hotkeys, feature runs, session gate reconcile, restore, and foreground WinEvents; deferred profile flush no longer blocked during trigger **감시** (`MainWindow`).

## [0.8.249] - 2026-07-22

### Fixed

- Startup / foreground-target dead hotkeys and zombie trigger **감시**: profile auto-switch used title-based matching while feature runs and hotkeys required stale `linkedTargetProcessPath` exe match — unified `runForegroundGateActive`, hotkey suppression, and capture-title gate on `foregroundProfileMatchesActive()`; foreground HWND binding checks title only; auto-heal linked exe path on profile sync; deferred trigger restore resumes after armed restore; **감시** UI hidden while waiting for foreground gate without an active engine (`MainWindow`).

## [0.8.248] - 2026-07-22

### Fixed

- Trigger mode **감시** armed/stopped state persists reliably in `profile-settings.json` `triggerArmedFeatureIds`: explicit user stop writes disarm immediately in `stopFeatureRun` (not only after engine teardown); first-template ROI confirm path persists armed before monitor launch; `saveSettings` always writes the armed-id array (empty clears prior state); silent restore creates a deferred trigger session when the foreground gate or target window is not ready yet instead of dropping restore (`MainWindow`, `ProfileManager`).

## [0.8.247] - 2026-07-22

### Fixed

- Feature list **F2** inline rename restored: main-window F2 shortcut and keyboard-hook defer when an editable feature is selected; list click restores keyboard focus; F2 no longer swallowed by feature hotkey bindings while PIPBONG is active (`FeatureListPanel`, `MainWindow`, `FeatureHotkeyGate`, `HotkeyManager`).

## [0.8.246] - 2026-07-22

### Added

- **`CrashManifestBuilder`**: per-incident **`manifest.json`** (structured crash/hang report for AI: fingerprint, exception, symbolic stack frames, breadcrumbs, workers, `suspectedCauses[]`); crash-root **`incidents.json`** index; git SHA in build fingerprint via `PIPBONG_GIT_SHA` (`PipbongVersion.h.in`, CMake `rev-parse`); `Win32StackWalker::collectStackFrames` for JSON stacks.
- **AGENTS.md §9.5 User preference profile (cumulative):** mandatory append-only record of director work/UI/technical preferences in the master handover doc only — no separate style files; agents skim at task start and append same-task when new signals appear (`ai-governance.mdc`, `immediate-handover.mdc`).
- **`DiagnosticHub`**: thread-safe breadcrumb timeline, mirrored application log (`app_log.txt`), and workflow worker heartbeats (`worker_status.txt`); integrated into crash/hang `report.txt`, ZIP export, and `CrashReporter::noteBreadcrumb` (`DiagnosticHub`, `CrashReporter`, `MainWindow`, `WorkflowEngine`).
- **대상 창** 서브 행 **중앙 고정** toggle: profile-scoped `pinSubTargetWindowToScreenCenter` in `profile-settings.json`; main and sub windows pin independently on their monitors (`MainWindow`, `ProgramSettings`, `TargetWindowCenterPin::syncWindow`).
- **마우스** block editor **고정 좌표** **연속 입력**: configurable arm hotkey (default **F2**); each target-window click while armed appends a fixed-coordinate Click block to the workflow using current button/action/modifier settings (`ClickContinuousInputRecorder`, `ClickContinuousInputHotkeySettings`, `ClickEditor`, `WorkflowEditorPanel::wireBlockEditorContinuousInput`).
- Workflow block list: selecting a **템플릿 매칭** block shows a subtle ROI outline on the linked target window while the row stays selected (`WorkflowImageFindSelectionRoiOverlay`, `WorkflowEditorPanel`); dismissed during run, loop-region pick, block editor, or multi-select.
- Workflow block list **Ctrl+C** / **Ctrl+V**: pasted blocks are all selected (including the last row); copy flashes sky-blue and paste flashes green glass across the **full row** (viewport overlay + uniform cell wash); **마우스** blocks in the range also pulse click feedback on the target window (`BlockListWidget`, `WorkflowEditorPanel`).
- Workflow block list: **직전 매칭** **마우스** blocks show `↳ 클릭·#N` in **동작** (suffix accent + tooltip) and a uniform 1 px `[` bracket on the left when the template block is immediately above (top hook on source row, vertical stem, bottom hook on click row); non-adjacent links show only the bottom hook on the click row (`BlockListWidget`, `WorkflowEditorPanel`).
- Trigger mode **타겟이 포커스가 아니어도 감지하고 동작**: per-feature option in **기능 편집**; JSON `triggerRunWithoutTargetForeground`; background poll/run when capture target is visible without foreground activation (`Feature`, `FeatureEditDialog`, `JsonSerializer`, `MainWindow::triggerBackgroundRunGateActive`).

### Changed

- Crash/hang **`report.txt`** adds **suspected causes (AI hints)**; ZIP export includes **`manifest.json`** (`CrashReporter`, `CrashManifestBuilder`).
- DiagnosticHub build fingerprint adds **gitSha**, Qt, and OpenCV versions (`DiagnosticHub`, `PipbongVersion.h.in`).
- Expanded diagnostic breadcrumbs: workflow block start/finish, hotkey trigger/hold, screen-region overlay pick, engine abandon (`WorkflowEngine`, `HotkeyManager`, `ScreenRegionOverlay`, `MainWindow`).
- Bottom **메모장** / **CPU 감시** / **계산기** buttons show toggle-on chrome (highlight fill) while their modeless dialogs are open; state syncs on show, hide, close, and tray minimize (`MainWindow::updateAuxiliaryToolButtonStates`).
- UI terminology **대상 창** → **타겟** (panel group, **타겟 지정**, settings/help, status/log, overlay messages); **창 지정** → **타겟 지정**; **창 미지정** → **타겟 미지정**; feature edit row **타겟**; click-block **대상** (Fixed/LastMatch/CurrentPosition) unchanged (`MainWindow`, `TargetWindowDetailPanel`, `ProfileEditDialog`, `FeatureEditDialog`, editors, `README.md`).
- Workflow block list column order and labels: **# → 종류 → 아이콘 → 동작** (was `# → ◻ → 동작 → 요약`); **종류** uses compact `blockTypeWorkflowListName` (매칭, 키, …); **동작** shows tap/hold/ROI/delay detail and **마우스** coordinate suffix (`·120,340`, `·직전`, `·현재`, `·+offset`) (`BlockListWidget`, `Block::listDetailSummary`, `ClickBlock`, `KeyPressBlock`, `WorkflowEditorPanel`).
- Workflow block list labels shortened where redundant: metric headers (**시간**, **탐색**, **시도**, **복귀**, **ROI**), loop-region chips (**반복**, `loopExitConditionShortLabel`), **종류**/**동작** text (`blockTypeWorkflowListName`, `ImageFindBlock::listDetailSummary`, `ClickBlock::listDetailSummary`).
- Main center-pin resolves the **메인** binding only (not auto main/sub); sub center-pin uses the profile sub binding (`MainWindow::findMainTargetHwndForCenterPin`, `findSubTargetHwndForCenterPin`).
- Crash/hang artifacts now include `breadcrumbs.txt`, `app_log.txt`, `worker_status.txt`, build fingerprint, breadcrumb digest, and stale-worker hints; `_purecall` / invalid-parameter handlers capture stack context via `RtlCaptureContext` (`CrashReporter`).

### Fixed

- Stopping a feature during ImageFind poll (e.g. **환전** infinite repeat with **계산기** open) no longer crashes with worker-thread `EXCEPTION_ACCESS_VIOLATION` write to null: `stopFeatureRun` defers `finishRunSession` until the abandoned engine worker exits; `sessionForEngine` resolves abandoned engines; worker fast-repeat `shouldContinue` checks `ExecutionContext::shouldStop()` before reading `m_runSessions` (`MainWindow`, `ExecutionContext`).
- **홀드** / repeat sessions no longer keep looping when PIPBONG, Cursor, or another non-target app is foreground: removed `isPipbongProcessForeground` bypass from `runForegroundGateActive`; worker fast-repeat `shouldContinue` and `reconcileRunSessionsWithForegroundGate` stop the engine when the gate closes; hold/repeat pause (`waitingForScopedTargetForeground`) instead of `finishRunSession` when the binding is still held; feature hotkeys suppressed when the linked target HWND is not foreground (`MainWindow`).
- Linked-profile features no longer run while foreground maps to the default profile (no profile binding match): `foregroundProfileMatchesActive` no longer treats PIPBONG focus as a match; `runForegroundGateActive` blocks when `profileIdForForegroundTitle` resolves to the default profile while a linked profile is active (`MainWindow`).
- Direct focus on a linked target window no longer requires a PIPBONG focus detour: profile auto-switch to the foreground-matched linked profile is immediate (not blocked by trigger **감시** or the 800 ms linked↔linked throttle when leaving **기본**); deferred linked switches flush when foreground already matches; main-only HWND binding accepts foreground HWND after title/path match (`syncProfileToForegroundWindow`, `flushDeferredProfileSwitchIfIdle`, `activeProfileForegroundBindingMatches`).
- Global feature hotkeys work while the linked target window stays foreground (PIPBONG never focused): startup, hotkey dispatch, and `startFeatureRun` sync profile/capture HWND from the foreground window before gate checks; `profileMainOrSubForegroundActive` uses foreground HWND title/path match for main-only bindings (`MainWindow`).
- Target panel no longer shows **● 미실행** while the linked game window is actually running: idle `syncEffectiveTargetWindowTitleToCapture` keeps the stored main binding for HWND lookup when the foreground gate blocks run capture; `updateTargetWindowDetails` resolves HWND read-only during active sessions; `findVisibleWindowMatchingTitle` falls back to title match when a stored exe path is stale (`MainWindow`, `ScreenCapture`).
- Linked-profile features no longer capture or run against a visible main/sub target while another app is foreground: `resolveAutoRunCaptureTargetTitleW` applies the foreground gate when only the main binding is set (no sub), removes background `findVisibleWindowMatchingTitle` fallback, and `foregroundMatchesScopedMainTarget` requires the foreground HWND to be the resolved main window; `runForegroundGateActive` final check uses HWND/path binding match only (`MainWindow`).
- Workflow block list drag-reorder works during trigger **감시** / **쿨다운** (and while other features are watching): trigger watch ambient repaint no longer recenters the viewport on the monitor block every 50 ms, and auto-scroll is skipped while a row drag is active (`BlockListWidget::applyActiveRowVisuals`).
- Workflow block list drag-reorder no longer blocks the GUI thread in Windows OLE `QDrag::exec()` (hang false-positive ~6 s with elevated PIPBONG over other apps): internal mouse-tracked reorder via `QEventLoop` + floating row pixmap instead of native DnD (`BlockListWidget::startDrag`).
- Trigger mode **감시** armed state (`triggerArmedFeatureIds` in `profile-settings.json`) no longer cleared on app exit or bulk `stopAllSessions`: shutdown/update teardown suppresses trigger persist disarm so the next launch restores **감시** via `restorePersistedTriggerSessions` (`MainWindow::stopAllSessions`).
- Trigger mode **쿨다운** feature-list blink: name text keeps alpha pulse (readable floor ~155) instead of fading to invisible or removing blink entirely (`FeatureListPanel`, `TriggerListAnimationRenderer`).
- Trigger cooldown run-button countdown arc/text and workflow block-list cooldown glass use higher minimum intensity so the row does not read as flat black on dark theme (`TriggerListAnimationRenderer`, `BlockListWidget`).
- Startup with the linked target window already foreground: profile/capture HWND binding and foreground gate reconcile on first `showEvent`; `syncProfileToForegroundWindow` binds capture when the active profile already matches; `resolveAutoRunCaptureTargetTitleW` resolves visible main/sub HWND without requiring a PIPBONG focus cycle; foreground WinEvent always refreshes effective capture title (`MainWindow`).
- Run log lines from workflow `logMessage` (e.g. ImageFind retry hints) now include the `[기능명]` prefix via `appendSessionLog`; removed duplicate unprefixed block-result lines that repeated `단계 N · 성공 · …` (`MainWindow::onEngineLog`, block `execute` paths).
- Profile-linked features no longer run against a visible target window while another app is foreground: **자동** capture resolution no longer falls back to background main/sub HWNDs; runs require profile main/sub foreground (or PIPBONG for in-app/hotkey start); trigger/workflow resume uses the same gate (`MainWindow::runForegroundGateActive`, `resolveAutoRunCaptureTargetTitleW`, `deferRunUntilScopedTargetForeground`).
- Unrelated profile features no longer run while another profile's linked window is foreground: `foregroundProfileMatchesActive` compares `ProfileManager::profileIdForForegroundTitle` to the active profile (default profile blocked when foreground matches a linked non-default profile) (`MainWindow`, `runForegroundGateActive`, `resolveAutoRunCaptureTargetTitleW`).
- Manual profile selection + focus on that profile's linked window is recognized again: active profile binding match uses foreground HWND title and linked exe path before cross-profile title heuristics; HWND disambiguation falls back to longer binding when enum order disagrees (`activeProfileForegroundBindingMatches`, `foregroundMatchesScopedMainTarget` / `SubTarget`).
- Trigger **감시** and ImageFind poll loops no longer match/capture a background game window while another app is foreground: `applyFeatureRunPoliciesToContext` installs `runForegroundGateActive` as the worker poll gate for all non-default profile sessions (not only `requireScopedTargetForeground`); foreground loss marks sessions `waitingForScopedTargetForeground` and resumes via `reconcileRunSessionsWithForegroundGate` on profile/foreground sync (`MainWindow`, `ImageFindBlock`, `ExecutionContext`).
- **중앙 고정** resolves HWND via linked `linkedTargetProcessPath` / `subLinkedTargetProcessPath` so substring title matches do not pin unrelated windows (`ScreenCapture::findVisibleWindowMatchingTitle`, `MainWindow::findMainTargetHwndForCenterPin`).
- Worker-thread crash (`EXCEPTION_ACCESS_VIOLATION` read `0x0`) when multiple trigger **감시** sessions ran concurrently: DXGI desktop duplication is mutex-serialized; workflow capture uses per-session cached target `HWND` via `ExecutionContext` instead of mutating global `ScreenCapture` on every ImageFind poll (`DxgiScreenCapture`, `ExecutionContext`, `ScreenCapture`, `ImageFindBlock`).
- GUI hang (~6 s) with trigger watch + feature edit **확인**: crash-context snapshot no longer runs `EnumWindows` on every 400 ms GUI heartbeat (throttled to 2 s; refreshed once on hang capture); removed per-poll `refreshSessionCaptureTarget` from `onBlockImageFindAttempt` (worker already refreshes HWND); crash snapshot prefers cached target `HWND`; deferred feature-list refresh after **기능 편집** accept; coalesced `pruneAbandonedEngines`; removed `FeatureEditDialog::adjustSize` on mode UI updates; safe font sizing when `QFont::pointSize()` is unset (`CrashReporter`, `MainWindow`, `FeatureListPanel`, `FeatureEditDialog`).

### Removed

## [0.8.245] - 2026-07-20

### Changed

- **프로그램 설정** dialog reorganized into category groups (**기능 실행**, **시작·종료**, **업데이트**, **권한·호환**, **템플릿 매칭**, **화면 표시**); inline `HintLabel` paragraphs removed — all option detail on control tooltips; shorter beginner-friendly labels (`ProgramSettingsDialog`, `.cursor/rules/program-settings-dialog.mdc`, AGENTS.md §8.13).

## [0.8.244] - 2026-07-20

### Changed

- Unified per–run-mode theme across the app via shared `FeatureRunModeTheme` helpers: workflow status bar mode chip, **기능 편집** mode preview chip and combo accent, workflow block-list running highlight, and trigger watch/cooldown defaults now use the same **홀드** amber / **무한 반복** blue / **트리거** jade-teal / **N회 반복** violet palette (`FeatureRunModeTheme.cpp`, `WorkflowRunStatusBar`, `FeatureEditDialog`, `BlockListWidget`, `TriggerListAnimationRenderer`).

## [0.8.243] - 2026-07-20

### Changed

- Feature list **방식** column and idle row chrome use per–run-mode theme colors: **홀드** amber, **무한 반복** blue, **트리거** jade-teal, **N회 반복** violet (`FeatureRunModeTheme`, `FeatureListPanel` mode chip, row wash, left accent bar).

## [0.8.242] - 2026-07-20

### Changed

- UI terminology: **주 대상 창** → **메인 창**, **서브 대상 창** → **서브 창** across main **대상 창** panel, profile edit, feature edit capture scope, window-list picker badges/legend, program settings, and status/log messages; list buttons **주 목록** → **메인 목록** (`MainWindow`, `ProfileEditDialog`, `FeatureEditDialog`, `TargetWindowListPicker`, `ProgramSettingsDialog`).

## [0.8.241] - 2026-07-20

### Fixed

- **메모장** typing no longer loses keys bound as feature hotkeys: when focus is in a text/numeric field inside hotkey-gate-exempt tool dialogs (memo, calculator, CPU watch), `FeatureHotkeyGate` blocks swallow/execution so keystrokes reach the editor (`FeatureHotkeyGate`, `HotkeyManager` LL hook).

## [0.8.240] - 2026-07-20

### Changed

- Shared `TargetWindowListPicker` (`src/ui/TargetWindowListPicker.*`): main window **주 목록** / **서브 목록** and profile **프로필 편집** use the same window-list dialog (HWND row format, legend, refresh, binding badges, hover preview, smart pre-selection); removed duplicate collectors and dialog code from `MainWindow` and `ProfileEditDialog`.
- Profile edit list buttons renamed **주 목록** / **서브 목록** to match the main **대상 창** panel (`ProfileEditDialog`).

## [0.8.239] - 2026-07-20

### Added

- **서브 대상 창** row: **지정** (click-to-pick) and **표시** buttons matching **주 대상 창** (`MainWindow::onPickSubTargetWindow`, `onShowSubTargetWindow`).
- `TargetWindowBindingRole` + accent colors: main feedback **green**, sub feedback **blue** — pick hover (`WindowPickerHoverOverlay`), list hover, border pulse, and selection-wave tint (`TargetWindowHighlightOverlay`, `WindowPicker`, `ScreenCapture::findVisibleWindowMatchingTitle`).
- Profile **기능 편집**: **지정** buttons for main and sub target windows (`ProfileEditDialog::pickTargetWindowByClick`).

### Changed

- Main/sub window-list pickers and **창 지정** hover pass binding role so highlight color matches **주 대상** vs **서브 창** badges (`MainWindow`, `ProfileEditDialog`).

## [0.8.238] - 2026-07-20

### Fixed

- GUI hang after feature run / **기능 편집** confirm: profile `.pipbong` package seal (`ProjectPackage::packDirectory` / `tar` wait up to 120 s) moved off the GUI thread via `QtConcurrent::run`; shutdown and export still seal synchronously (`MainWindow::sealActiveProfilePackage`, `CMakeLists.txt` `Qt6::Concurrent`).
- Abandoned `WorkflowEngine` leak (hang report showed 11 engines with live workers): `finishRunSession` and inactive `startFeatureRun` reuse now call `abandonSessionEngine` instead of destroying engines on the GUI thread; `pruneAbandonedEngines` shuts down idle workers with `stopAndWaitBounded` and caps the list at 4 (`MainWindow`).
- Duplicate workflow panel refresh: `refreshWorkflowEditor` passes `refreshList=false` to `setProjectDirectory` before `setFeature` (`WorkflowEditorPanel`, `MainWindow`).

## [0.8.237] - 2026-07-20

### Changed

- **대상 창** panel: **주 대상 창** / **서브 대상 창** group captions; **주 목록** and **서브 목록** open dedicated pickers (`MainWindow`).
- Profile **기능 편집**: **주 대상 창 목록** / **서브 대상 창 목록** button labels and dialog titles (`ProfileEditDialog`).

### Fixed

- Window list picker selection preview: pulsing border on the hovered/selected HWND now animates during modal `QDialog::exec()` via `QTimer` refresh instead of Win32 `SetTimer` (`WindowPickerHoverOverlay`); list opens with immediate hover on the current row; profile edit picker uses the same hover + confirm wave (`MainWindow`, `ProfileEditDialog`).

## [0.8.236] - 2026-07-20

### Fixed

- Trigger mode **감시** no longer stalls without ImageFind poll attempts after a main↔sub capture-target round-trip (e.g. in-game on main, then back to launcher sub): `ensureTriggerMonitorEnginesRunning` relaunches the monitor worker when the session UI still shows **감시** but the engine stopped; capture-scope migration and foreground changes schedule the same relaunch (`MainWindow`).

## [0.8.235] - 2026-07-20

### Fixed

- Trigger mode **감시** with **자동 (메인·서브)** capture scope no longer stays locked on the main target HWND after the user switches to the profile sub window (launcher): `refreshSessionCaptureTarget` re-resolves during monitoring when the auto heuristic picks sub; `syncEffectiveTargetWindowTitleToCapture` pushes the new title to active trigger monitor worker contexts (`MainWindow`).

## [0.8.234] - 2026-07-20

### Changed

- Manual and automatic in-app updates no longer block with a warning when a workflow is running: `stopRunningSessionsForUpdate()` stops active runs and continues the update flow (`MainWindow::onUpdateButtonClicked`, `onCheckForUpdates`, `maybeStartAutomaticUpdate`).

## [0.8.233] - 2026-07-20

### Added

- Crash/hang reports: `threads.txt` with GUI, watchdog, and up to 48 other process thread stacks; hang diagnostics (silent ms, heartbeat age); foreground-window section; RtlGetVersion OS build, memory, elevation, process CPU time; WARN/CRIT/FATAL log digest (40 lines); `CrashReporter::noteUserAction` records last button click (`CrashReporter`, `Win32StackWalker`, `CrashReportSystemInfo`, `MainWindow`).

### Changed

- Application context snapshot expanded: abandoned engines, per-session capture lock/trigger cooldown/stop/poll state/running block summary, resolved target HWND, open dialog class+title, modeless tools, mouse lock, profile-switch deferral (`MainWindow::buildCrashReportContextSnapshot`).
- Hang minidumps include data segments, handle data, and unloaded modules; DbgHelp symbol search path includes executable directory (`CrashReporter`, `Win32StackWalker`).

## [0.8.232] - 2026-07-20

### Fixed

- GUI hang (~6+ s) when stopping multiple concurrent trigger **감시** sessions or exiting with active runs: `stopAllSessions` and **실행 중지** no longer call blocking `WorkflowEngine::stopAndWait()` on the UI thread — engines are stopped and moved to `m_abandonedEngines` while `finishRunSession` tears down UI state immediately (`MainWindow::abandonSessionEngine`, `stopFeatureRun`, `stopAllSessions`, `stopSessionEngineForProfileSwitch`).
- `WorkflowEngine::stopAndWait` no longer falls back to an unbounded `QThread::wait()` when the bounded timeout expires; destructor uses `stopAndWaitBounded(250ms)` only (`WorkflowEngine`).

## [0.8.231] - 2026-07-20

### Fixed

- Trigger mode **실행 중지** now tears down the session when stop is requested during 감시/쿨다운/동작: `stopFeatureRun` finishes idle trigger sessions immediately and `handleTriggerEngineFinished` no longer relaunches monitor/action after `repeatSession` is cleared (`MainWindow`).
- Trigger **감시** polls refresh the worker capture target from the session locked title on each attempt so main→sub HWND handoff during monitoring works without UI-thread `ScreenCapture` writes (`ExecutionContext::setTargetWindowTitleForWorker`, `MainWindow::onBlockImageFindAttempt`).

## [0.8.230] - 2026-07-20

### Added

- Per-feature trigger **목록 표시** animation settings in **기능 편집** (visible when **트리거 모드**): **애니메이션 설정…** opens `TriggerModeAnimationSettingsDialog` to edit **감시** / **쿨다운** / **동작** list visuals (style, accent color, speed, sonar options); persisted as JSON `triggerListAnimations` on `Feature` (`TriggerListAnimationSettings`, `TriggerListAnimationRenderer`, `FeatureEditDialog`).

## [0.8.229] - 2026-07-20

### Changed

- Feature list trigger **감시** mode column: static ◎ glyph replaced with animated sonar/radar icon (expanding ripples, rotating sweep arc, pulsing center) so active monitoring reads as in progress (`FeatureListPanel::paintTriggerWatchModeIcon`).

## [0.8.228] - 2026-07-20

### Fixed

- Profile switch no longer blocks the GUI for 6+ seconds (false hang report): `stopAllSessionsForProfileSwitch` uses `WorkflowEngine::stopAndWaitBounded(250ms)` and abandons slow workers to `m_abandonedEngines` instead of indefinite `QThread::wait()` (`WorkflowEngine`, `MainWindow`).
- Foreground profile auto-switch defers while trigger **감시** sessions are active and coalesces rapid switches (800 ms minimum interval); deferred switch runs when sessions end (`MainWindow::syncProfileToForegroundWindow`, `flushDeferredProfileSwitchIfIdle`).
- ImageFind / screen capture honors workflow stop during capture: `ScreenCapture` checks `ExecutionContext::shouldStop()` via `InputSimulator::activeExecutionContext()`; extra stop checks in `ImageFindBlock` poll loop.

## [0.8.227] - 2026-07-20

### Added

- Crash reports include **system** block (OS/Qt/DPI/screens), **application context** snapshot (profile, targets, selected feature, running sessions), and **recent critical messages** digest (`CrashReportSystemInfo`, `CrashReporter::setContextProvider`, `MainWindow::buildCrashReportContextSnapshot`).
- **`Win32StackWalker`**: DbgHelp `StackWalk64` + `SymFromAddr` / `SymGetLineFromAddr64` for symbolic stacks when PDBs are available; linked `dbghelp`.
- Hang reports capture **GUI thread stack** via `SuspendThread` + `GetThreadContext` (separate **watchdog thread stack** section); `kind: hang|crash|qt_fatal` in `report.txt` + `kind.txt`.
- **`CrashReportDialog`**: hang-specific title (**응답 없음 오류 보고서**), optional user note (`user_note.txt`), **ZIP으로 저장** (`CrashReporter::exportReportFolderAsZip` via `tar.exe`).

### Changed

- GUI hang heartbeat refreshes cached context snapshot every 400 ms (watchdog never calls `MainWindow` directly).

## [0.8.226] - 2026-07-20

### Added

- **GUI hang watchdog** (`CrashReporter::installGuiHangWatchdog`): background thread detects main-thread heartbeat loss (~6 s); writes hang report, launches detached `--crash-report` viewer, or shows Win32 fallback message when spawn fails (`CrashReporter`, `main.cpp`).

### Fixed

- Crash/hang report viewer: when `CreateProcess` for `--crash-report` fails or `QMetaObject::invokeMethod` cannot reach the GUI thread, fall back to detached viewer or topmost `MessageBox` so reports are not silently lost (`CrashReporter`).

## [0.8.225] - 2026-07-20

### Fixed

- Crash `EXCEPTION_ACCESS_VIOLATION` in `opencv_core4.dll` during ImageFind: `TemplateCache::getOrLoad` now returns `shared_ptr<PreparedTemplate>` so multi-template blocks and background prefetch no longer use dangling references after LRU eviction (`TemplateCache`, `ImageFindBlock`).
- `QFont::setPointSize` warnings when block-list loop/if badges or profile **기본** pill use pixel-sized fonts (`BlockListWidget`, `ProfileListWidget`).

## [0.8.224] - 2026-07-19

### Added

- **`scripts/ensure-dev-isolation.ps1`**: one-shot dual-Cursor setup (settings check, workspace-gated F5 fix, Qt deploy if `platforms/qwindows.dll` missing); `.cursor/rules/dual-cursor-isolation.mdc`; AGENTS.md §3.1 **Dual Cursor windows**.

### Changed

- **`build-common.ps1`**: on `vcpkg-running.lock`, **wait** for release instead of killing global `cmake`/`vcpkg` (safe when another Cursor window builds another project); `Wait-ForRepoVcpkgLock` before first configure; `Test-CMakeCachePathMismatch` clears `build/` on folder rename (already present).
- **`recover-ide-build.ps1`**: default local-only recovery; **`-KillGlobalBuildProcesses`** opt-in for machine-wide cmake/vcpkg/msbuild kill.
- **`fix-pipbong-cursor-f5.ps1`**: F5 → Build and Run **only when** `config.pipbong.f5BuildAndRun` (other Cursor windows keep their F5/debug).
- **`build-and-run.ps1`**: auto-runs `deploy-qt.ps1` when Qt platform plugin is missing.
- **`build-release.ps1`**: warn when `platforms/qwindows.dll` is absent (not only `Qt6Core.dll`).

## [0.8.223] - 2026-07-19

### Changed

- Workflow panel status bar replaces the **워크플로우** caption with a breadcrumb **프로필 › 기능 › 동작 방식** (profile chip, feature chip, run-mode chip); library preview shows **라이브러리** as the profile segment (`WorkflowRunStatusBar`, `WorkflowEditorPanel`, `MainWindow::refreshWorkflowEditor`).

## [0.8.222] - 2026-07-19

### Changed

- Session run policy sim runs automatically on **every successful PIPBONG link** via CMake `POST_BUILD` (`PIPBONG_RUN_POLICY_SIM_ON_BUILD` default ON, `scripts/run-policy-sim-postbuild.ps1`); `build-release.ps1` no longer invokes sim separately — any `cmake --build … --target PIPBONG` path gets the same gate; skip with `PIPBONG_SKIP_POLICY_SIM=1`.

## [0.8.221] - 2026-07-19

### Added

- **`SessionRunPolicyInvariants`**: exhaustive grid (~990 states) + seeded fuzz (4096 samples) over `SessionRunPolicy` with Korean violation messages; `PIPBONGPolicySim` writes `build/policy-sim-report.txt` via `--report=`.
- **`build-release.ps1`** runs policy sim after PIPBONG link (skip with env `PIPBONG_SKIP_POLICY_SIM=1`).

### Changed

- `SessionRunPolicySim` manual scenarios expanded (hold/trigger disarm, stale session); failure output is bilingual (English id + Korean explanation).

## [0.8.220] - 2026-07-19

### Added

- **`SessionRunPolicy`** (`src/app/SessionRunPolicy.*`): shared session/workflow policy helpers (active session, active workflow burst, early-loop mouse lock, workflow refresh deferral, update vs center-pin gates).
- **`PIPBONGPolicySim`** headless scenario runner (`src/tools/SessionRunPolicySim.cpp`) and **`scripts/run-policy-sim.ps1`** — regression checks for trigger watch/action/cooldown, hold/repeat between loops, multi-feature, and update vs center-pin policy.

### Changed

- `MainWindow` session policy methods delegate to `SessionRunPolicy` (single source of truth with the sim).
- `hasAnyRunningSession()` now uses `SessionRunPolicy::hasAnyRunningSession` (active session semantics) instead of a non-empty session map alone.

## [0.8.219] - 2026-07-19

### Changed

- In-app update check/install no longer blocked by trigger **감시** or **쿨다운** alone; only blocks while a workflow engine worker is actively running (`MainWindow::hasAnyActiveWorkflowEngine`).
- **Active workflow run** policy unified: `MainWindow::activeWorkflowFeatureIds` drives `FeatureListPanel` edit/run guards instead of duplicating trigger visual-kind logic.

### Fixed

- **현재 위치** mouse clicks (`InputSimulator::clickAtCursor`, `clickAtCursorOnTarget`) suspend the mouse-lock hook during injection so **초기 루프 마우스 잠금** no longer blocks them.
- Trigger (and other) sessions pick up project workflow edits at safe boundaries: immediate refresh when the engine is idle, otherwise deferred until the next monitor/action launch with a title-bar hint (`FeatureRunSession::deferredSessionWorkflowRefresh`, `MainWindow::requestSessionWorkflowRefresh`, `launchTriggerMonitor`, `launchTriggerActionRun`, `onProjectModified`).

## [0.8.218] - 2026-07-19

### Fixed

- **초기 루프 마우스 잠금** no longer swallows workflow **마우스** blocks: low-level mouse-lock hook is suspended during PIPBONG `SetCursorPos`/click injection so synthetic moves are not snapped back to the lock point (`MouseCenterLock::beginSyntheticPointerOperation`, `InputSimulator`).
- Mouse-lock reconcile re-applies early-loop clip for sessions that use only **초기 루프 마우스 잠금** (no center/current-position lock), not only when those other locks are enabled (`MainWindow::reconcileMouseLocksFromRunningSessions`).

## [0.8.217] - 2026-07-19

### Fixed

- Trigger mode **초기 루프 마우스 잠금** no longer clips the cursor during **감시** or **쿨다운**: early-loop lock applies only in the **동작** phase after a template match; monitor start uses center/current-position locks only; re-entering monitor releases any engaged early lock; each trigger action run resets as loop 1 (`MainWindow::isEarlyLoopMouseLockWindow`, `launchTriggerMonitor`, `launchTriggerActionRun`).

### Changed

- **기능 편집** **초기 루프 마우스 잠금** tooltip clarifies trigger mode applies the lock only during the post-match workflow run, not while watching (`FeatureEditDialog`).

## [0.8.216] - 2026-07-18

### Fixed

- Cross-profile feature copy-drop, library import/save drag, and library drawer reorder no longer blocked when any feature session exists (including trigger **감시**): `canTransferFeatures()` always allows transfers; profile list drop target stays enabled (`MainWindow`, `FeatureListPanel`).
- Feature list and library list reorder/transfer no longer gated on `hasAnyActiveWorkflowRun()` — only per-row drag is blocked for features in an active workflow burst (`FeatureListPanel`, `FeatureListWidget::setRowDragEnabledPredicate`).

## [0.8.215] - 2026-07-18

### Fixed

- Feature list mutations no longer blocked globally when another feature has a trigger **감시** / **쿨다운** session: removed `hasAnyRunningSession()` gate from list edit policy; only the feature in an **active workflow burst** (hold/repeat/trigger action) is blocked for F2 rename, delete, and workflow edit (`MainWindow::updateRunUiState`, `FeatureListPanel::isFeatureInActiveWorkflowRun`, `refreshListMutationPolicy`).
- Feature list **이름 바꾸기** (F2), **삭제**, context **라이브러리에서 가져오기**, and library drawer import work while unrelated features are in trigger watch (`FeatureListPanel`).
- List drag-reorder and library reorder blocked only while any feature is in active workflow burst, not during trigger watch alone (`FeatureListPanel::hasAnyActiveWorkflowRun`).

## [0.8.214] - 2026-07-18

### Fixed

- **메모장** window position/size no longer jumps on reopen or profile switch: frameless dialog stores explicit screen + frame geometry (`memo/placement/*`), restores only on first show per instance, persists after drag/close/hide; migrates legacy `memo/geometry` (`MemoDialog`).

## [0.8.213] - 2026-07-18

### Fixed

- Feature list **Ctrl+C** / **Ctrl+V** and context **복사** / **붙여넣기** work while other features have active sessions (e.g. trigger **감시**); paste no longer requires global `m_editControlsEnabled` (`FeatureListPanel`).

### Changed

- Feature list copy/paste supports multi-selected rows (same order as selection); paste inserts all copied features below the selection (`FeatureListPanel`).

## [0.8.212] - 2026-07-18

### Changed

- Feature **기능 편집** **초기 루프 마우스 잠금** is available in all run modes (홀드, N회 반복 ×1, 트리거, …), not only multi-loop / loop-interval modes (`FeatureEditDialog`).

## [0.8.211] - 2026-07-18

### Fixed

- Feature list double-click / **편집** no longer blocked when another feature has an active session (e.g. trigger **감시**): `isFeatureEditableAt` allows editing any non-running feature; trigger watch/cooldown row still editable per existing rule (`FeatureListPanel`).

## [0.8.210] - 2026-07-18

### Fixed

- Crash (`EXCEPTION_ACCESS_VIOLATION` read `0x90`) opening **감지 피드백** / click / window-selection feedback settings: preview widgets guarded against zero/negative paint geometry before allocating `QImage` buffers; minimum preview size 160×196; caption font uses pixel size when point size is unset (`ClickPointerFeedbackPreviewWidget`, `WindowSelectionFeedbackPreviewWidget`).

## [0.8.209] - 2026-07-18

### Changed

- Template-match pointer feedback UI renamed **실행 위치 피드백** → **감지 피드백** in **템플릿 매칭** block editor (**기본 감지 피드백 사용**, **설정** button); **기능 편집** tooltip **클릭·매칭** → **클릭·감지** (`ImageFindEditor`, `FeatureEditDialog`, `ProgramSettingsDialog` hint).
- **감지 피드백** settings dialog (`PointerFeedbackDialogKind::Detection`): per-part colors **성공·중심** / **성공·링** / **실패·중심** / **실패·링**; preview alternates success/miss (`ClickPointerFeedbackSettingsDialog`, `ClickPointerFeedbackPreviewWidget`, `PointerFeedbackSettings`, `WorkflowMatchFeedbackOverlay`, `ClickPointerFeedbackRenderer`).

## [0.8.208] - 2026-07-18

### Fixed

- **서브 대상 창만** + **지정한 대상 창이 활성(포커스)일 때만 동작** with trigger mode: poll **시도 횟수** no longer increments while the main game window (or other non-sub HWND) is focused — scoped foreground check uses HWND disambiguation instead of title substring length heuristics (`MainWindow::scopedTargetForegroundActive`, `foregroundMatchesScopedSubTarget` / `foregroundMatchesScopedMainTarget`).
- Trigger monitor defers engine start until the scoped target window is foreground (same as other run modes); resume after wait preserves first-start UI (`launchTriggerMonitor`, `deferRunUntilScopedTargetForeground`, `FeatureRunSession::triggerMonitorUiInitialized`).

## [0.8.207] - 2026-07-18

### Added

- Per-block **실행 위치 피드백** in **템플릿 매칭** block editor: **기본 실행 위치 피드백 사용** (legacy green/red match pulse) or **설정…** for custom animation; JSON `matchPointerFeedback` on `ImageFind` blocks (`ImageFindBlock`, `ImageFindEditor`, `WorkflowMatchFeedbackOverlay`, `MainWindow::onBlockMatchResult`).

### Changed

- Restored **프로그램 설정** **실행 위치 피드백 (기본)** for global click + default animation; per-block customization lives on **템플릿 매칭** blocks only (`ProgramSettingsDialog`, `ClickPointerFeedbackSettingsDialog` title/hint).

### Fixed

- Reverted mistaken v0.8.206 placement of per-block pointer feedback on **마우스** blocks (`ClickBlock`, `ClickEditor`); click pulses use global `PointerFeedbackSettings::click()` again.

### Removed

- `Click` JSON `clickPointerFeedback` and **마우스** block editor **클릭 피드백 애니메이션** group (v0.8.206 regression).

## [0.8.206] - 2026-07-18

### Added

- Per-block **클릭 피드백 애니메이션** in **마우스** block editor: **기본 클릭 피드백 사용** or **설정…** opens the same preview dialog as before; stored per block as JSON `clickPointerFeedback` (`ClickBlock`, `ClickEditor`, `PointerFeedbackSettings` JSON helpers, `WorkflowMatchFeedbackOverlay` per-pulse settings).

### Changed

- Click pointer feedback at run time uses each **Click** block's resolved settings (block override or legacy app default from `PointerFeedbackSettings::click()` when unset); overlay pulse lifetime/render follow per-block values (`ClickBlock`, `ExecutionContext`, `WorkflowEngine`, `MainWindow`).

### Removed

- **프로그램 설정** **마우스 클릭 피드백 애니메이션** group — editing moved to each **마우스** block (`ProgramSettingsDialog`).

## [0.8.205] - 2026-07-18

### Changed

- Crash report dialog shows immediately when a fatal error occurs (Qt fatal on the GUI thread, or a detached `PIPBONG.exe --crash-report` viewer for SEH/CRT crashes) instead of only on the next launch; next-startup pending dialog remains as fallback (`CrashReporter`, `CrashReportDialog`, `main.cpp`).

## [0.8.204] - 2026-07-18

### Fixed

- Profile switch crash `QThread: Destroyed while thread is still running`: `WorkflowEngine::stopAndWait` no longer deletes the worker after a timed `wait()` when the thread is still running; profile switch uses the default stop wait instead of a 250 ms cap (`WorkflowEngine`, `MainWindow::stopAllSessionsForProfileSwitch`).
- Target window detail panel no longer calls `QFont::setPointSizeF(-1)` when applying pixel-sized labels (removes repeated `setPointSizeF` warnings on profile refresh).

## [0.8.203] - 2026-07-18

### Added

- Crash reporting: on fatal error writes `report.txt`, `recent_log.txt`, and optional `crash.dmp` under `%LOCALAPPDATA%/PIPBONG/PIPBONG/crash/`; next launch shows **이전 실행 오류 보고서** with copy and open-folder actions; **도움말 → 오류 보고서** reopens the latest report (`CrashReporter`, `CrashReportDialog`, `main.cpp`, `MainWindow`).

## [0.8.202] - 2026-07-18

### Fixed

- Crash when the main target window closed and capture should fall back to the profile sub target: trigger monitor no longer rewrites `ScreenCapture` from the UI thread on each ImageFind poll (`MainWindow::onBlockImageFindAttempt`); worker thread refreshes stale HWND via `ExecutionContext::refreshTargetWindowHandle` before each poll (`ImageFindBlock`); idle capture sync prefers `resolveAutoRunCaptureTargetTitleW` sub fallback (`MainWindow::syncEffectiveTargetWindowTitleToCapture`, `syncTargetWindowTitleToCapture`); `captureWithClientBitBlt` guards invalid HWND (`ScreenCapture`).

## [0.8.201] - 2026-07-18

### Changed

- Workflow run status bar **N회 반복** chip shows the configured repeat count (e.g. **1회 반복**, **5회 반복**) instead of generic **N회 반복** / **N회 반복 ×N** (`WorkflowRunStatusBar`).

## [0.8.200] - 2026-07-18

### Added

- Program settings **프로필 선택 시 대상 창으로 포커스 이동** (`program/focusTargetWindowOnProfileSelect`, default on): manual profile switch activates the linked target window; when off, profile restore skips target activation for resumed trigger sessions (`ProgramSettings`, `ProgramSettingsDialog`, `MainWindow::switchToProfile`, `restorePersistedTriggerSessions`, `FeatureRunSession::skipTargetActivationOnStart`).

## [0.8.199] - 2026-07-18

### Fixed

- Profile auto-switch no longer flips to the default profile when Alt+Tabbing from a linked target window back to PIPBONG: defer unmatched→default while Alt is held or the foreground title is empty; re-validate before default fallback; restore the last linked profile when PIPBONG gains focus shortly after an automatic default switch; receive foreground WinEvents for the PIPBONG process (`MainWindow::syncProfileToForegroundWindow`).

## [0.8.198] - 2026-07-17

### Changed

- Workflow panel status bar order: **▶/■ 실행** → **워크플로우** → **동작 방식** chip → feature name → loop stats (`WorkflowRunStatusBar`).
- Status bar leading **▶/■** is now a real run/stop button (same toggle as the feature list ▶ column); disabled with tooltip for Hold mode and empty workflows (`WorkflowRunStatusBar`, `WorkflowEditorPanel`, `MainWindow`).

## [0.8.197] - 2026-07-17

### Changed

- Workflow panel status bar: **동작 방식** chip (**홀드** / **무한 반복** / **트리거** / **N회 반복**) is shown leftmost before **▸ 워크플로우** and the feature name (`WorkflowRunStatusBar`).

## [0.8.196] - 2026-07-17

### Added

- Feature **기능 편집** option **지정한 대상 창이 활성(포커스)일 때만 동작**: when checked with **메인 대상 창만** or **서브 대상 창만**, workflow runs and trigger/ImageFind polls pause until that window is foreground; JSON `requireScopedTargetForeground` (`Feature`, `FeatureEditDialog`, `JsonSerializer`, `ExecutionContext::scopedTargetPollGate`, `ImageFindBlock`, `MainWindow::scopedTargetForegroundActive`).

## [0.8.195] - 2026-07-17

### Added

- **Workflow run status bar** shows the selected feature's run mode chip (**홀드** / **무한 반복** / **트리거** / **N회 반복 ×N**) beside the feature name (`WorkflowRunStatusBar`, `WorkflowEditorPanel`).

### Fixed

- **중앙 고정** did not move the window when a profile **서브 대상 창** was configured: center-pin sync now refreshes capture bindings, resolves the auto main/sub target title, skips minimized HWNDs, and re-finds before `SetWindowPos` (`MainWindow::prepareCenterPinTargetWindow`, `TargetWindowCenterPin`).

## [0.8.194] - 2026-07-17

### Added

- Feature list **▶** column shows a spinning buffer-style arc with remaining cooldown seconds centered during trigger-mode post-match cooldown (`FeatureListPanel::paintTriggerCooldownRunButton`).

### Changed

- Trigger cooldown countdown in the feature list **방식** column uses readable **`N초`** text instead of `◔N`.

### Fixed

- Trigger cooldown countdown never appeared in the feature list: `scheduleTriggerCooldown` now sets `triggerCooldownEndsAtEpochMs` before `updateRunUiState()` so `setTriggerCooldownStates` receives the end timestamp (`MainWindow`).

## [0.8.193] - 2026-07-17

### Fixed

- Crash when the main target window closed and the sub target (launcher) should take over: UI thread no longer rewrites global `ScreenCapture` state during active feature runs (`updateTargetWindowDetails`, `syncTargetWindowCenterPin`); **자동 (메인·서브)** sessions migrate capture to the sub window when the locked main window disappears without flipping on mere focus changes during trigger cooldown (`refreshSessionCaptureTarget`, trigger poll refresh); stale/destroyed `HWND` guards in `findTargetWindow`, `getWindowBounds`, `captureWithScreenBitBlt`, `captureWithPrintWindow`.

## [0.8.192] - 2026-07-17

### Added

- Feature list **방식** column shows live trigger cooldown countdown (`◔N` seconds remaining) while trigger mode is in the post-match cooldown phase; **◎** during trigger watch (`FeatureRunSession` cooldown end timestamp, `FeatureListPanel`, `MainWindow::updateRunUiState`).

## [0.8.191] - 2026-07-17

### Changed

- **트리거** mode **감시** / **쿨다운** 중에도 해당 기능 **더블클릭**·**편집**·컨텍스트 **편집**으로 **기능 편집** dialog opens; workflow burst (`RunningAction`) and other run modes unchanged (`FeatureListPanel::isTriggerSettingsEditableAt`, `editFeatureAt`).

## [0.8.190] - 2026-07-17

### Changed

- Feature editor per-feature target scope label **캡처 대상** → **대상 창**; tooltip describes the feature's run target window, not capture-only (`FeatureEditDialog`).

## [0.8.189] - 2026-07-17

### Added

- Per-feature **캡처 대상** scope in **기능 편집**: **자동 (메인·서브)** / **메인 대상 창만** / **서브 대상 창만**; JSON `captureTargetScope` (`Auto` / `MainOnly` / `SubOnly`, omitted when `Auto`); run session locks capture title via scoped `resolveRunCaptureTargetTitleW` (`FeatureCaptureTargetScope`, `Feature`, `FeatureEditDialog`, `JsonSerializer`, `MainWindow`).

## [0.8.188] - 2026-07-17

### Changed

- Exit no longer shows a confirmation dialog when a workflow is running; **종료** / **파일 → 종료** / tray **종료** call `prepareForShutdown()` immediately (`MainWindow::requestApplicationQuit`, `closeEvent`).

## [0.8.187] - 2026-07-17

### Changed

- Trigger mode **쿨다운** editor uses seconds (0–600, 1 s step) instead of milliseconds; JSON still stores `triggerCooldownMs`; feature list tooltip and run log show seconds (`FeatureEditDialog`, `Feature`, `FeatureListPanel`, `MainWindow`).

## [0.8.186] - 2026-07-17

### Added

- Trigger mode armed/stopped state persists per profile in `profile-settings.json` as `triggerArmedFeatureIds`; restored on app startup and profile switch (`ProfileManager`, `MainWindow::restorePersistedTriggerSessions`); cleared only on explicit user stop, feature delete, or when the feature is no longer trigger-capable.

## [0.8.185] - 2026-07-17

### Changed

- Trigger mode **쿨다운** (JSON `triggerCooldownMs`): feature editor label/tooltip clarify this is the post-**success** wait before the next monitor pass — separate from ImageFind **탐지 재시도** (`pollIntervalMs`); cooldown applies only after a successful 1-loop run; failed runs resume monitoring immediately (`FeatureEditDialog`, `MainWindow::handleTriggerEngineFinished`, `FeatureListPanel`).

## [0.8.184] - 2026-07-17

### Changed

- Trigger mode feature-list run/enable accents and row chrome use refined jade-teal instead of warm amber/gold; workflow block-list trigger watch/cooldown glass tints and target-window scan ring updated to match (`FeatureListPanel`, `BlockListWidget`, `WorkflowMatchFeedbackOverlay`).

## [0.8.183] - 2026-07-17

### Fixed

- Trigger mode action phase no longer fails instantly with **트리거 상태 오류** (~1 ms): `ExecutionContext::resetStop()` preserves `lastMatch` when `imageFindPrimedBlockIndex` is set for the monitor→action handoff; `ImageFindBlock` falls back to a normal poll if primed state is stale instead of hard-failing (`ExecutionContext`, `ImageFindBlock`).

## [0.8.182] - 2026-07-17

### Fixed

- Feature/trigger run capture target no longer forces the main game window when a profile **서브 대상 창** is configured: `resolveRunCaptureTargetTitleW` uses foreground sub when focused, otherwise prefers a resolvable sub binding (e.g. hotkey from PIPBONG) before main; session `lockedCaptureTargetTitle` still prevents cooldown relaunch drift (`MainWindow`).

## [0.8.181] - 2026-07-17

### Fixed

- Trigger mode (and all feature runs) no longer capture the profile **서브 대상 창** when the **주 대상** game window is running: `resolveRunCaptureTargetTitleW` prefers a resolvable main binding over sub; session `lockedCaptureTargetTitle` is fixed at run start and reused for trigger monitor relaunches instead of re-resolving from foreground focus (`FeatureRunSession`, `MainWindow`, `ScreenCapture::hasVisibleWindowMatchingTitle`).

## [0.8.180] - 2026-07-17

### Changed

- Trigger mode visual feedback refined to warm amber tones aligned with normal run highlight: removed neon cyan radar glyph and loud breathing text; feature list uses subtle champagne row wash and soft accent bar; workflow block list **◎** / **◔** glass tint matches running amber family at lower intensity for cooldown; target-window trigger scan rings use muted gold instead of bright cyan (`FeatureListPanel`, `BlockListWidget`, `WorkflowMatchFeedbackOverlay`).

## [0.8.179] - 2026-07-17

### Changed

- Target window detail panel reflows when the log/target horizontal splitter resizes: three width bands (comfortable / compact / narrow) re-wrap metadata fields and stack the title badge without clipping; layout rebuilds only when the band changes (`TargetWindowDetailPanel`, `MainWindow`).

## [0.8.178] - 2026-07-17

### Changed

- Feature list running highlight: prism shimmer/glow now covers the full row card (gradient wash, sheen sweep, border halo, accent bar) instead of animating only the feature name text; run/stop button, enable toggle, and mode column pick up matching prism accents (`FeatureListPanel`).

## [0.8.177] - 2026-07-17

### Changed

- Workflow panel header: loop count, last/average duration, and success/fail status shown as terminal-style stat chips (`WorkflowRunStatusBar`) instead of a single plain text title line (`WorkflowEditorPanel`).

### Fixed

- Release link: add missing `HintLabel.cpp` to `CMakeLists.txt` (was referenced by multiple dialogs but not compiled).

## [0.8.176] - 2026-07-17

### Fixed

- Trigger mode watch polling failed to match templates that worked in N-repeat runs: always activate the target window before monitor capture (no hotkey skip), refresh capture HWND binding on every monitor relaunch, reset corrected/remembered ROI session state between watch cycles, skip ROI flash overlay and remembered-position replay during trigger watch (`MainWindow`, `ImageFindBlock`).

## [0.8.175] - 2026-07-17

### Changed

- Running feature list name glow: replaced harsh full-spectrum rainbow with a slower prism palette (lavender → azure → ice → lilac → rose), chromatic soft glow, and matching left accent bar (`FeatureListPanel`).

## [0.8.174] - 2026-07-17

### Changed

- Trigger mode visual feedback distinct from normal runs: feature list cyan breathing **감시** glow + radar glyph during monitoring, muted amber during cooldown; workflow block list **◎** / **◔** row chrome with ambient pulse; target-window pointer overlay uses slow cyan **TriggerScan** rings instead of red miss pulses while watching (`FeatureListPanel`, `BlockListWidget`, `WorkflowMatchFeedbackOverlay`, `MainWindow`).

## [0.8.173] - 2026-07-17

### Fixed

- Feature hotkeys did not stop idle run sessions (trigger cooldown, loop-interval wait, etc.): `stopFeatureRun` now calls `finishRunSession` when the workflow engine is not running, so the next hotkey press can start cleanly (`MainWindow`).
- **메모장** / **계산기** / **CPU 감시** open no longer block global feature hotkeys — only edit/configuration dialogs still gate bindings (`FeatureHotkeyGate`, tool dialogs).
- Suppressed hotkeys show a short title-bar hint when PIPBONG is focused or a blocking edit dialog is open (`MainWindow::notifyFeatureHotkeySuppressed`).

## [0.8.172] - 2026-07-17

### Fixed

- Trigger mode monitoring stopped after a single template-miss poll (unlike N-repeat which keeps polling): `applyFeatureRunPoliciesToContext` no longer applies **연속 감지 실패 시 종료** miss limit during trigger watch; `ImageFindBlock` ignores per-block return-to-previous / retry miss caps while `triggerMonitorBlockIndex` is active; failed watch logs the reason before session end (`MainWindow`, `ImageFindBlock`).

## [0.8.171] - 2026-07-16

### Changed

- `ListDragAutoScroll` edge auto-scroll minimum crawl speed lowered: fractional step (0.15 px/tick at barely outside edge) with carry accumulator; cubic ramp instead of quadratic (`ListDragAutoScroll`).

## [0.8.170] - 2026-07-16

### Changed

- `ListDragAutoScroll` drag sensitivity halved again: edge max step 4→2 px/tick, max-speed overshoot threshold 160→320 px, wheel scale 0.65→0.325 (`ListDragAutoScroll`).

## [0.8.169] - 2026-07-16

### Fixed

- Workflow block list drag-reorder: mouse wheel scroll while gripping a row now works reliably on Windows — `ListDragAutoScroll` uses a low-level `WH_MOUSE_LL` hook for `WM_MOUSEWHEEL` during `QDrag::exec()` (Qt native/event filters do not receive wheel messages in the drag loop); wheel step uses page-based pixels instead of `singleStep` 1; block-list `qApp` filter no longer requires the cursor over the table rect (`ListDragAutoScroll`, `BlockListWidget`).

## [0.8.168] - 2026-07-16

### Changed

- `ListDragAutoScroll` edge auto-scroll sensitivity lowered: slower tick (24 ms), max step 4 px/tick at ~160 px overshoot, quadratic speed ramp so slight cursor past the list edge scrolls gently (`ListDragAutoScroll`).

## [0.8.167] - 2026-07-16

### Fixed

- Workflow block list drag-reorder: mouse wheel scroll during row drag on Windows — `WM_MOUSEWHEEL` native filter in `ListDragAutoScroll` (Qt wheel events are not delivered during `QDrag::exec()`); `BlockListWidget` restores `qApp` wheel event filter during `startDrag` (`ListDragAutoScroll`, `BlockListWidget`).

## [0.8.166] - 2026-07-16

### Fixed

- Feature list **라이브러리** drawer collapsed: vertical splitter handle hidden/disabled and pane height pinned so the feature/library split cannot be dragged while folded (`FeatureListPanel::updateFeatureLibrarySplitterHandle`, `clampFeatureLibrarySplitterSizes`).

## [0.8.165] - 2026-07-16

### Fixed

- `ListDragAutoScroll` drag autoscroll regression (v0.8.164): poll cursor globally for the whole drag session so edge scroll continues when the pointer leaves the list (`dragLeave` no longer stops it); use `mapFromGlobal(QCursor::pos())` instead of clamped drag-event coordinates for overshoot; restore wheel scroll via scroll-area/viewport/`qApp` filters and `BlockListWidget::wheelEvent` (`ListDragAutoScroll`, `ReorderableListWidget`, `BlockListWidget`, `CalculatorDialog`).

## [0.8.164] - 2026-07-16

### Changed

- `ListDragAutoScroll`: edge auto-scroll speed scales with how far the cursor is **outside** the list viewport (no scroll while inside); max step reduced (8 px/tick at ~96 px overshoot); wheel scroll during drag softened (~65%); timer re-reads cursor each tick for live speed (`ListDragAutoScroll`).

## [0.8.163] - 2026-07-16

### Added

- Shared `ListDragAutoScroll` (`src/ui/widgets/ListDragAutoScroll.*`): edge auto-scroll and mouse-wheel scroll during drag sessions — default for `ReorderableListWidget` (feature / library / profile lists, including cross-panel drop targets), `BlockListWidget` (reorder + **구간 반복** range pick), and calculator spreadsheet (formula cell pick + cell move drag).

### Changed

- Workflow block list drag scroll logic refactored onto `ListDragAutoScroll` (same behavior as v0.8.161–0.8.162).

## [0.8.162] - 2026-07-16

### Added

- Workflow block list drag-reorder: mouse wheel scrolls the list while a row is held during drag, updating the drop insertion line (`BlockListWidget`).

## [0.8.161] - 2026-07-16

### Added

- Workflow block list drag-reorder auto-scroll: holding a dragged row near the top or bottom edge of the list scrolls the viewport so long workflows can be reordered without releasing the drag (`BlockListWidget`).

## [0.8.160] - 2026-07-16

### Fixed

- Sub-target window (**서브 창으로 지정**) now resolves for template capture, ROI preview, and ImageFind match test when the main game window is not running or when the sub window is focused: `ScreenCapture` falls back to the sub title binding; `MainWindow::syncTargetWindowTitleToCapture` syncs both bindings before block editor open (`ScreenCapture`, `MainWindow`, `WorkflowEditorPanel`).

## [0.8.159] - 2026-07-16

### Changed

- Main window **메모장**, **CPU 감시**, and **계산기** buttons toggle their modeless dialogs: a second click closes the window when it is already visible (`MainWindow::onMemo`, `onSpikeWatch`, `onCalculator`).

## [0.8.158] - 2026-07-16

### Fixed

- **메모장** close (×) did not persist closed state: frameless custom close uses programmatic `close()` so `QCloseEvent::spontaneous()` was false; `closeEvent` now always writes `memo/open/{profileId}` unless `prepareForApplicationShutdown()` preserves open on app exit (`MemoDialog`, `MainWindow::prepareForShutdown`).

## [0.8.157] - 2026-07-16

### Changed

- **메모장** chrome uses app theme colors (`palette(base)` / `palette(mid)` / `UiThemeColors`) instead of yellow post-it styling; frameless card layout retained (`MemoDialog`).

## [0.8.156] - 2026-07-16

### Changed

- **메모장** UI redesigned as a frameless post-it note: warm paper gradient, soft shadow, folded corner, profile caption, borderless editor, header drag-to-move, and minimal close control (`MemoDialog`).

## [0.8.155] - 2026-07-16

### Changed

- **메모장** open/closed state is stored per profile (`QSettings` `memo/open/{profileId}`) instead of globally; switching profiles shows or hides the memo window according to each profile's saved state (`MemoDialog`, `MainWindow::syncMemoDialogProfile`).

## [0.8.154] - 2026-07-16

### Added

- **메모장** open/closed state persists in `QSettings` `memo/open` and restores on app startup when the user left the memo window open (`MemoDialog`, `MainWindow::restoreMemoDialogOpenState`).

## [0.8.153] - 2026-07-16

### Added

- Feature list panel: vertical `QSplitter` between the feature table and **라이브러리** drawer so users can drag to resize heights when the library is expanded; sizes persist under `featureList/libraryVertical_v1` (`FeatureListPanel`, `MainWindow`).

## [0.8.152] - 2026-07-16

### Changed

- Main window **로그 / 대상 창** vertical splitter can be dragged further down (more workflow space): lowered bottom-panel minimum heights (`TargetWindowDetailPanel`, `LogPanelWidget`, `MainWindow`) and added `clampMainVerticalSplitterSizes()` on drag/restore.

## [0.8.151] - 2026-07-16

### Changed

- Main window **창 목록** picker marks the current **주 대상** and **서브 창** bindings with colored row tint, bold text, and **● 주 대상** / **● 서브 창** badges; legend shown above the list (`MainWindow::onPickTargetWindowFromList`).

## [0.8.150] - 2026-07-16

### Added

- Main window **창 목록** picker: **서브 창으로 지정** sets the selected window as the profile sub-target (`commitActiveProfileSubTargetWindow`, `ProfileManager::updateProfileSubTargetBinding`); target detail panel shows **● 서브 창** when the foreground/displayed window matches the sub binding (`TargetWindowDetailPanel`, `MainWindow::updateTargetWindowDetails`).

## [0.8.149] - 2026-07-16

### Fixed

- Workflow block list hover highlight no longer sticks on the last row when the cursor moves over empty viewport space below the rows (`BlockListWidget` hover uses `rowAt` instead of `rowAtViewportY` clamp).

## [0.8.148] - 2026-07-16

### Added

- Workflow block list: **Enter** on a selected block row opens the block editor (single selection; same as double-click / preview click) (`BlockListWidget`, `WorkflowEditorPanel::onEditBlock`).

## [0.8.147] - 2026-07-16

### Added

- **메모장** standalone tool (like **계산기** / **CPU 감시**): bottom **메모장** opens modeless `MemoDialog`; plain-text notes persist per profile as `profiles/{profileId}/memo.txt` (included in `.pipbong` mirror); auto-save on edit, profile switch, and shutdown; window geometry in `QSettings` `memo/geometry` (`ProfileMemoStore`, `MemoDialog`, `MainWindow`).

## [0.8.146] - 2026-07-16

### Changed

- List header bottom-edge row-height drag sensitivity halved again: `kListRowHeightDragPixelsPerStep` 4 → 8 (`UiResizeHandle`, `ListColumnHeaderWidget`).

## [0.8.145] - 2026-07-16

### Changed

- List header bottom-edge row-height drag: lower sensitivity — 4 mouse px per 1 px row height via `UiResizeHandle::scaleListRowHeightDragDelta` (`ListColumnHeaderWidget`; feature list + workflow block list).

## [0.8.144] - 2026-07-16

### Changed

- Feature list: F2 inline rename editor and all row cells use horizontal center alignment (`FeatureListItemDelegate`, `configureListItem`).

## [0.8.143] - 2026-07-15

### Fixed

- Workflow vertical splitter (block list vs **블록 추가**): removed `DampedSplitter` that fought Qt handle drag and could collapse the block list with no recovery; stock `QSplitter` with pane minimum heights (120/88 px), `clampWorkflowSplitterSizes()` on drag, resize, and after settings restore; persistence key `workflowEditor/vertical_v2` (`WorkflowEditorPanel`, `MainWindow`).

### Removed

- `DampedSplitter` and `UiResizeHandle::kSplitterDragPixelsPerStep`.

## [0.8.142] - 2026-07-15

### Changed

- Workflow editor vertical splitter drag sensitivity: `kSplitterDragPixelsPerStep` 3 → 8 (8 mouse px per 1 px pane resize; `DampedSplitter`).

## [0.8.141] - 2026-07-15

### Added

- List column header resize handover: AGENTS.md §8.11 + always-applied `.cursor/rules/list-column-header-resize.mdc`; verified code reference git tag `v0.8.141`.

### Fixed

- Workflow editor: block-list vs **블록 추가** vertical splitter stays draggable when no feature is selected (no longer disables the whole panel in `WorkflowEditorPanel::refresh`).

## [0.8.140] - 2026-07-15

### Changed

- Workflow editor vertical splitter (block list vs **블록 추가**): lower drag sensitivity — 3 mouse pixels per 1 px pane resize via `DampedSplitter` (`UiResizeHandle::kSplitterDragPixelsPerStep`, `WorkflowEditorPanel`).

## [0.8.139] - 2026-07-15

### Changed

- `README.md`: plain concise Korean landing page — removed badge wall, emoji sections, and marketing copy; kept install, usage, build, and warning only.

## [0.8.138] - 2026-07-15

### Added

- Feature list header shows all row columns (**사용**, **▶**, **기능**, **방식**, **키**) with divider guides at every boundary; **사용**/**▶** widths are persisted and draggable (`FeatureListColumnLayout`, `FeatureListPanel`).

## [0.8.137] - 2026-07-15

### Fixed

- Workflow block list header: missing divider/hit-test between **동작** and **요약** — added `summaryDividerX` so the column boundary is draggable like other metrics (`BlockListWidget`).

## [0.8.136] - 2026-07-15

### Fixed

- List column header divider guides: brighter theme-aware vertical lines plus centered `|` glyph so workflow/feature header column separators are visible on dark backgrounds (`ListColumnHeaderWidget::paintDividerGuides`).

## [0.8.135] - 2026-07-15

### Fixed

- Workflow block list header: resize cursor (`SplitH`) on column dividers — divider hit-test and guide lines use live `QTableWidget::columnViewportPosition` / `columnWidth` (not layout math drift); `ListColumnHeaderWidget` adds `WA_Hover` + `enterEvent`/`leaveEvent` cursor refresh (`BlockListWidget`, `ListColumnHeaderWidget`).

## [0.8.134] - 2026-07-15

### Fixed

- Workflow block list custom header labels disappeared (v0.8.133): restore layout-based `blockListColumnEdges` paint/hit-test in header coordinates (with table `frameWidth` inset) instead of broken `viewport()->mapTo()` column positions; keep pairwise divider resize (`BlockListWidget`).

## [0.8.133] - 2026-07-15

### Fixed

- Workflow block list header column resize: pairwise left/right column width transfer on divider drag (fixes inverted resize when only the right column shrank from its far edge); **요약** width stored explicitly in `BlockListColumnLayout` and slack filled only on panel resize, not on every drag; header divider positions and labels read from `QTableWidget::columnViewportPosition` so header and body stay aligned (`BlockListWidget`).

## [0.8.132] - 2026-07-15

### Added

- Shared `ListColumnHeaderWidget` (`src/ui/widgets/ListColumnHeaderWidget.*`): draggable column-header chrome, divider guides, and row-height edge used by both feature list and workflow block list.
- Workflow block list uses the same custom header pattern as the feature list: `ListColumnHeaderWidget` above the table, stock `QHeaderView` hidden, `BlockListColumnLayout` with flex **요약** and **매칭** pinned right; layout persisted under `workflowBlockList/columns` (`BlockListWidget`, `WorkflowEditorPanel`, `MainWindow`).

### Changed

- Feature list header refactored onto `ListColumnHeaderWidget` via `FeatureListPanel::wireListColumnHeader` (behavior unchanged).

## [0.8.131] - 2026-07-15

### Removed

- Workflow block list custom column-header resize/layout code (`configureBlockListHeader`, `layoutBlockListColumns`, `applyHeaderResizeModes`, `applyBlockListHeaderResizeModes`); header is stock Qt with initial column widths only (`BlockListWidget`, `WorkflowEditorPanel`, `MainWindow`).

## [0.8.130] - 2026-07-15

### Fixed

- Workflow block list: **요약** right-side columns resize again via stock Qt — Interactive metrics + Stretch **요약** + Fixed **매칭**; stop assigning explicit **요약** widths (that blocked dividers) and drop the broken custom Fixed drag header (`BlockListWidget`).

## [0.8.129] - 2026-07-15

### Fixed

- Workflow block list column drag resize: handle mouse on the header viewport eventFilter with global-X delta, `setColumnWidth` + protected layout so dragged columns actually move; removed header row-height drag (not needed) (`BlockListColumnHeader`).

## [0.8.128] - 2026-07-15

### Fixed

- Workflow block list header: show horizontal resize cursor on column dividers (viewport mouse tracking + hover; stop Fixed-section `QHeaderView::mouseMoveEvent` from clearing the cursor) (`BlockListColumnHeader`).

## [0.8.127] - 2026-07-15

### Changed

- Workflow block list column resize rewritten: custom `BlockListColumnHeader` with all sections `Fixed` (no Qt Interactive/Stretch); divider drag resizes the correct neighbor (**요약** right edge resizes **동작 시간** etc.); **요약** fills leftover width; **매칭** stays pinned on the right (`BlockListWidget`).

## [0.8.126] - 2026-07-15

### Fixed

- Workflow block list: **요약** is `Stretch` again (not `Fixed`) so column dividers to its right resize Interactive neighbors normally; **매칭** stays `Fixed` on the panel right (`BlockListWidget`).

## [0.8.125] - 2026-07-15

### Changed

- Workflow block list column header rewritten cleanly: Interactive metric columns only; **요약** and **매칭** are `Fixed` with `layoutBlockListColumns()` keeping **매칭** on the panel right edge and **요약** filling slack; removed filler/StretchLastSection/header `saveState` persistence that kept regenerating broken layouts (`BlockListWidget`, `MainWindow`).

## [0.8.124] - 2026-07-15

### Fixed

- Workflow block list: pin **매칭** to the panel right edge (`QHeaderView::Fixed`); **요약** auto-fills leftover width without middle `Stretch` (avoids inverted resize); Interactive metric columns clamp on overflow (`BlockListWidget`); header persistence key `workflowBlockList/header_v3`.

## [0.8.123] - 2026-07-15

### Changed

- Workflow block list column resize rewritten to stock Qt: all 12 data columns `QHeaderView::Interactive`, `setStretchLastSection(true)` so **매칭** fills leftover width; removed filler column, layout sync/crush logic, and forced horizontal-scroll-off (`BlockListWidget`); header persistence key `workflowBlockList/header_v2` (discards prior broken layouts).

## [0.8.122] - 2026-07-15

### Fixed

- Workflow block list: hide the trailing layout-only filler column header so **매칭** is the rightmost visible header; filler width still absorbs slack without an extra header cell (`BlockListWidget`).

## [0.8.121] - 2026-07-15

### Fixed

- Workflow block list header layout overflow: removed multi-column crush shrink and custom `BlockListHeaderView`; stock `QHeaderView::Interactive` data columns plus a fixed empty filler column sized to `viewport − dataWidth` (only **요약** shrinks when saved widths exceed the panel); restores default widths when a crushed layout is detected on load (`BlockListWidget`).

## [0.8.120] - 2026-07-15

### Fixed

- Workflow block list right-edge column resize: visible trailing `Stretch` filler (not hidden) so **매칭** is not clipped; `BlockListHeaderView` restores ±10 px divider hit-testing across hidden **ROI 보정** and clamps overflow on resize (`BlockListWidget`).

## [0.8.119] - 2026-07-15

### Fixed

- Workflow block list column resize: **요약** no longer uses `QHeaderView::Stretch` in the middle of the table (fixes dead handle at **요약|동작 시간** and inverted resize on columns to the right); all data columns are `Interactive` with a hidden trailing `Stretch` filler column absorbing slack (`BlockListWidget`).

### Changed

- Workflow block list column resize uses stock `QHeaderView::Interactive` instead of custom `BlockListHeaderView`; header-bottom row-height drag kept via `QObject` event filter (`BlockListWidget`).

## [0.8.118] - 2026-07-15

### Added

- Program-wide interactive hover feedback: `UiHoverFeedback::programWideStyleSheet` applied once in `Application` (buttons, tool buttons, combos/edits/spins, stock list/table items, header sections, splitter handles, scrollbar grips, tabs); feature / profile / library list rows and workflow block rows paint `State_MouseOver` / tracked hover tint; hotkey binding chips and **고정/랜덤** switch show hover (`UiHoverFeedback`, list delegates, `AnimatedTwoWaySwitch`).

## [0.8.117] - 2026-07-15

### Added

- Shared `UiResizeHandle::configureSplitter` (12 px handle, non-collapsible panes); applied to all `QSplitter` instances including main window, workflow editor, **CPU 감시** section panes, and click / window-selection feedback settings dialogs (`UiResizeHandle`, `UiStateManager`, `SpikeWatchDialog`, feedback settings dialogs).

### Changed

- **CPU 감시**: process table / culprit / spike event log use a vertical splitter with persisted sizes (`spikewatch/sectionSplitter`).
- Click / window-selection feedback settings: preview vs form use a horizontal splitter with persisted sizes.

## [0.8.116] - 2026-07-15

### Changed

- Bottom **CPU 감시** opens the spike-watch dialog and starts monitoring immediately (`SpikeWatchDialog::startMonitoringIfIdle`, `MainWindow::onSpikeWatch`); closing the dialog still stops sampling.

## [0.8.115] - 2026-07-15

### Added

- Profile **서브 대상 창**: optional secondary window title (e.g. game launcher) in **프로필 편집**; stored in `profile-settings.json` as `subTargetWindowTitle` / `subLinkedTargetProcessPath`; foreground auto-switch matches main or sub title (`ProfileManager::profileIdForForegroundTitle`); feature run start picks effective capture target from the focused window via `resolveEffectiveTargetTitleW` (`ProfileEditDialog`, `MainWindow`).

## [0.8.114] - 2026-07-15

### Fixed

- Feature hotkeys are blocked while inline F2 rename is active in the feature list: `FeatureHotkeyGateScope` held from edit start until editor close (`FeatureListPanel`).

## [0.8.113] - 2026-07-15

### Added

- Feature list inline rename: select a feature and press **F2** (or context menu **이름 바꾸기**) to edit the name in place over the name column; Enter commits, Esc cancels (`FeatureListWidget`, `FeatureListPanel`, `FeatureListItemDelegate`).

## [0.8.112] - 2026-07-15

### Fixed

- Feature binding hotkeys no longer start or stop other features while any in-app edit/tool dialog is open (modal or modeless): `FeatureHotkeyGate` treats every visible `QDialog` as a blocker (`FeatureHotkeyGate`, `HotkeyManager`).

## [0.8.111] - 2026-07-15

### Fixed

- Profile auto-switch no longer flips to the default profile when Alt+Tabbing from a linked target window back to PIPBONG: ignore shell/Alt+Tab transient foreground windows, keep current profile while PIPBONG is focused, and delay unmatched→default fallback ~400 ms (`MainWindow::syncProfileToForegroundWindow`).

## [0.8.110] - 2026-07-15

### Added

- Program settings **실행 로그 최대 줄 수** (100–10000, default 1000) persisted as `program/logMaxLines`; applied live to `LogPanelWidget` (`ProgramSettings`, `ProgramSettingsDialog`, `MainWindow`).

### Fixed

- ImageFind block editor: adjusting **임계값** no longer rescales the template thumbnail — removed needless preview refresh on threshold change and scale to a fixed preview slot size (`ImageFindEditor`).

## [0.8.109] - 2026-07-15

### Changed

- ImageFind **템플릿 색상** **컬러** / **자동**(color template): color templates match on BGR channels and reject effectively grayscale haystack regions so a desaturated on-screen copy no longer hits; **흑백** unchanged (`ImageMatcher::findPeakMatchBgr`, `requiresColorHaystackRegion`, `ImageFindBlock`, `ImageFindEditor` tooltip).

## [0.8.108] - 2026-07-15

### Fixed

- Hold / infinite-repeat fast loops no longer freeze the UI when failures repeat at 0 ms: worker loop UI updates coalesce on the main thread (one pending flush instead of per-iteration `QTimer::singleShot`), loop log lines throttle to ~500 ms with `+N` batch suffix, and `LogPanelWidget` caps pending HTML batches (48) and retained lines (1000) (`MainWindow`, `FeatureRunSession`, `LogPanelWidget`).

## [0.8.107] - 2026-07-15

### Changed

- Early-loop mouse lock unlock: any block failure during the first N loops counts toward `unlockMouseOnBlockFailureCount` — removed per-block `#` selector (`unlockMouseOnBlockFailureBlock` JSON dropped; legacy key ignored on load); `FeatureEditDialog` shows **실패 시 해제** only.

## [0.8.106] - 2026-07-15

### Added

- Feature **기능 편집** **초기 루프 마우스 잠금**: optional first-N-loop cursor clip to last template-match screen point (`lockMouseDuringFirstLoopCount` JSON); **실패 N회** early unlock on any block finish failure during the lock window (`unlockMouseOnBlockFailureCount`, `MouseCenterLock::updateFixedLockPoint`, `MainWindow`, `FeatureEditDialog`).

## [0.8.105] - 2026-07-14

### Added

- CPU spike watch **범인 추정 (의심 순위)**: session `CpuCulpritAnalyzer` scores processes from spike top-1/trigger counts, weighted spike CPU, sample leadership, and elevation during high system load; live table + summary in `SpikeWatchDialog`; clipboard export appends culprit report.

## [0.8.104] - 2026-07-14

### Fixed

- CPU spike watch **중지** now stops promptly: `requestStop()` is thread-safe atomic (no queued slot on a blocked worker thread), sleep is interruptible in 50 ms chunks, and process enumeration honors abort (`CpuMonitorWorker`, `SpikeWatchDialog`).

### Changed

- CPU spike watch Top N table shows process exe icons via `ProcessIconCache` and resolved `executablePath` from `QueryFullProcessImageNameW` (`ProcessCpuSampler`, `SpikeWatchDialog`).

## [0.8.103] - 2026-07-14

### Added

- **CPU 스파이크 감시** standalone diagnostic tool (like **계산기**): bottom **CPU 감시** opens modeless `SpikeWatchDialog`; worker-thread Win32 CPU sampling (`SystemCpuSampler`, `ProcessCpuSampler`), Top N process table, absolute/relative spike detection with event log and clipboard export (`CpuSpikeDetector`, `CpuMonitorWorker`); settings in `QSettings` `spikewatch/*`; optional PIPBONG feature-run correlation (`MainWindow`).

## [0.8.102] - 2026-07-14

### Fixed

- Hold / **무한 반복** fast repeat no longer re-enters the UI thread between zero-delay loop iterations: `WorkflowEngine` worker runs consecutive loops in one job with `ExecutionContext::WorkerFastRepeatCallbacks`; loop stats/UI updates are queued asynchronously; all repeat UI hooks respect `suppressRepeatUi` (`WorkflowEngine`, `ExecutionContext`, `MainWindow`).

## [0.8.101] - 2026-07-14

### Fixed

- Hold / **무한 반복** fast repeat mouse stutter regression (v0.8.100): restore throttled loop log and workflow title timing during `suppressRepeatUi`; start the next zero-delay loop iteration before UI publish work; skip pointer-feedback overlay and redundant `updateRunUiState` on repeat iterations (`MainWindow`, `ExecutionContext`).

## [0.8.100] - 2026-07-14

### Added

- ImageFind **첫 루프 위치 기억 (루프마다 순서대로 제공)**: loop 1 captures all threshold hits in the search ROI (top-to-bottom, left-to-right) on first detection; each workflow loop round `N` replays stored hit `N` without capture/matching (`rememberMultiMatchPositions` JSON, `ExecutionContext`, `ImageFindBlock`, `ImageFindEditor`); shown only when the feature supports multi-loop sessions.
- Program-wide performance tracing: scoped `PerfTrace` timers on profile switch, project load, hotkey sync, and workflow refresh (`pipbong.perf.trace` logging category; `PerfTrace.h`).
- Profile project LRU cache (4 entries, mtime-invalidated) and in-memory profile-settings cache (`ProfileManager`).
- Global OpenCV template LRU cache with background prefetch (`TemplateCache`, `RunWarmup`); workflow block-list ImageFind thumbnail LRU (`WorkflowEditorPanel`).

### Changed

- Main window placement persists per monitor: saves screen name + frame geometry to `QSettings` (`ui/state/mainWindow/placement/*`); restores on startup before first show (not cursor monitor); first launch centers on primary screen (`UiStateManager`, `MainWindow`, `main.cpp`).
- ImageFind **이전 복귀** supports per-block **연속 감지 실패 N회** before jumping to the previous template-matching block (`returnToPreviousMissLimit` JSON, default 1; `ImageFindBlock`, `ImageFindEditor`).
- ImageFind failure-handling tooltips aligned with `WorkflowRunner::resolveImageFindDetectionFailure` order (retry phase 1 → return vs retry phase 2; miss-limit accumulation; edge cases) (`ImageFindEditor`, `BlockListWidget`).
- Profile switch fast path: optimistic list selection, skip unchanged profile-settings disk write, bounded 250 ms session stop wait, project cache hit avoids JSON parse, single feature-list/workflow refresh, deferred target-detail panel on auto-switch (`MainWindow`, `FeatureListPanel`).
- Foreground profile auto-switch passes Win32 HWND hint to `ScreenCapture` (500 ms TTL) to skip `EnumWindows` on the same tick (`ScreenCapture`, `MainWindow`).
- Hotkey sync skips full hook reinstall when project hotkey fingerprint is unchanged (`HotkeyManager`).
- Run warmup prefetches selected feature templates on the UI thread first, then remaining templates on a background thread (`RunWarmup`).

### Fixed

- Foreground-window profile auto-switch now reacts directly to Win32 `EVENT_SYSTEM_FOREGROUND`; the first 50 ms precise poll remains only as fallback, replacing the former two stable 250 ms polls that added 250–500 ms of visible lag (`MainWindow`).
- Fast Hold / infinite-repeat workflows no longer reinstall low-level input-interrupt hooks or clone the workflow graph on every loop; loop logs remain one entry per iteration but batch their `QTextEdit` rendering every 50 ms to avoid blocking physical mouse-hook delivery (`MainWindow`, `UserInputInterruptMonitor`, `LogPanelWidget`).
- Hold / **무한 반복** loop completion log and workflow title timing update every iteration again (removed 10-loop throttle in `logLoopCompletion`; per-block run log/UI suppression during fast repeats unchanged).
- Hold mode no longer releases physically held Shift/Ctrl/Alt when the feature session ends: skip synthetic Hold-hotkey release when PIPBONG never injected that key/button into the target app (fixes mouse Hold + click-only workflows sending a spurious side-button UP); `forceKeyUp` skips modifier VKs still physically down; run-end keyboard restore skips session-start user holds; client PostMessage clicks include physical modifier flags (`InputSimulator`, `MainWindow`, `ExecutionContext`, `FeatureRunSession`).
- ImageFind **첫 루프 위치 기억** replays by workflow loop round (`runLoopNumber`) — loop 1 → hit 1, loop 2 → hit 2, … — not per block execution within the same loop (`ImageFindBlock`, `ExecutionContext`).
- ImageFind **이전 복귀** / **재시도** failure handling no longer requires feature **연속 감지 실패 시 종료** or loop-region miss limit: blocks with either option enabled treat one failed poll as detection failure (`ImageFindBlock`, `ImageFindEditor` tooltips).
- ImageFind **이전 복귀** at the first template-matching block wraps to the last one; **재시도** advance from the last wraps to the first (`WorkflowRunner`).
- ImageFind **이전 복귀** block-list feedback: ~560 ms hold at full purple glass plus ~840 ms fade, brighter tint, `↓`/`↩` index labels kept over running `▶`, dual-row scroll, and no interrupt by later row flashes (`BlockListWidget`).

### Removed

## [0.8.99] - 2026-07-13

### Added

- **창 지정 애니메이션** program settings (parity with click pointer feedback): dedicated dialog with live preview, replay, reset-to-defaults, timing/speed/style/color/opacity/size/effect toggles; persisted in `QSettings` `program/windowSelectionFeedback/*`; shared `WindowSelectionFeedbackRenderer` drives overlay and preview (`WindowSelectionFeedbackSettingsDialog`, `WindowSelectionFeedbackPreviewWidget`, `PointerFeedbackSettings::windowSelection`, `ProgramSettingsDialog`, `TargetWindowHighlightOverlay`).

## [0.8.98] - 2026-07-13

### Changed

- Target-window selection animation redesigned as a modern lock-on confirmation: luminous radar ping ring (gaussian-soft, white-hot wavefront) expanding with exponential ease-out, trailing echo ring, brief center bloom, edge glow frame rising as the ping reaches the borders, and corner brackets sliding in with a spring overshoot; 60 fps timer (16 ms) and 1.0 s duration replace the flat circle fill (`TargetWindowHighlightOverlay`).

## [0.8.97] - 2026-07-12

### Fixed

- Profile list linked-program icon no longer flickers between the PIPBONG default and a live window icon: prefer cached `linked-target-icon.png` first; stop returning a generic file icon when the exe path is missing; persist exe path and cache icon on first live window match; cache icon on **창 지정** even when path lookup is delayed (`MainWindow::refreshProfileList`, `iconForProcessPath`, `ProfileManager::iconFromExecutablePath`, `commitActiveProfileTargetWindow`).

## [0.8.96] - 2026-07-12

### Added

- **`.pipbong` profile package** (ZIP): bundles `project.json`, `templates/`, and profile settings; local mirror at `profiles/{profileId}.pipbong` sealed on debounced auto-save and shutdown while the hot workspace folder stays under `profiles/{profileId}/` for fast profile switches (`ProjectPackage`, `ProfileManager`, `MainWindow`).
- **파일 → PIPBONG 패키지 가져오기 / 내보내기**: import unpacks a shared `.pipbong` into a new AppData profile; export defaults to `Documents/PIPBONG/Exports` (`MainWindow`).

## [0.8.95] - 2026-07-11

### Fixed

- Profile list keeps the linked program icon after the app is uninstalled or the exe is missing: cache `linked-target-icon.png` in the profile folder on window pick / live exe resolution; `refreshProfileList` falls back to the cached PNG when `linkedTargetProcessPath` no longer exists on disk (`ProfileManager`, `MainWindow`).

## [0.8.94] - 2026-07-11

### Fixed

- Hold **현재 위치** click loop (e.g. **무한클릭**) mouse stutter with pointer feedback off: stop injecting `WM_MOUSEMOVE` before client clicks; always use target-window `PostMessage` taps when HWND is available (not only when the button is already down); suppress per-block UI/log signals on Hold/infinite repeat iterations; continue zero-delay repeats immediately without `QTimer::singleShot(0)`; skip repeat-iteration `activateTargetWindow` (`InputSimulator`, `ClickBlock`, `ExecutionContext`, `WorkflowEngine`, `MainWindow`).

## [0.8.93] - 2026-07-11

### Fixed

- Hold + **현재 위치** same mouse-button loop (e.g. **무한클릭** with Hold LMB): rapid `SendInput` LMB pulses no longer fight physical button hold while moving the cursor — when the button is already down, taps post `WM_*BUTTON*` to the target client at the live cursor (`InputSimulator::clickAtCursorOnTarget`, `ClickBlock`).
- Click pointer-feedback overlay during fast **현재 위치** loops no longer repaints the full 4K target window every 33 ms — coalesces to one moving click pulse and renders only a small region around active pulses (`WorkflowMatchFeedbackOverlay`).

## [0.8.92] - 2026-07-10

### Fixed

- Hold hotkey first loop: same-key KeyPress Tap (e.g. Hold **Q** + **Q 탭**) no longer waits on a leading pulse gap when the physical key was swallowed — tap fires immediately; hold start uses `DirectConnection`, defers non-critical UI/log work, and pre-clones workflow before the worker runs (`InputSimulator`, `ExecutionContext`, `MainWindow`).

## [0.8.91] - 2026-07-10

### Changed

- Feature **기능 편집** run mode label **누를 동안** → **홀드** in **동작 방식** combo; matching tooltips and feature list **방식** column (`FeatureEditDialog`, `FeatureListPanel`, `MainWindow`).

## [0.8.90] - 2026-07-10

### Fixed

- Keyboard block editor key capture works for keys also bound as feature hotkeys: when `FeatureHotkeyGate` is active (block editor, feature hotkey capture, program settings), low-level hook no longer swallows matching physical keys — only blocks hotkey execution (`HotkeyManager`).

## [0.8.89] - 2026-07-10

### Fixed

- Feature hotkey keys no longer reach the target app while bound: low-level hook now swallows every matching physical key-down (including Windows auto-repeat) and the paired release for **누를 동안** / toggle keyboard and mouse bindings (`HotkeyManager`).

## [0.8.88] - 2026-07-10

### Fixed

- Hold mode (**누를 동안**) stops immediately when the binding key is released: hook KEYUP ends the session without waiting on `GetAsyncKeyState` recheck timers (up to ~256 ms); removed blocking loop-interval `pulseHeldKeyGap` on the UI thread; run UI updates on hold end; workflow interruptible sleep uses 10 ms steps (`HotkeyManager`, `MainWindow`, `ExecutionContext`).

## [0.8.87] - 2026-07-10

### Fixed

- Hold mode (**누를 동안**): releasing the feature hotkey now immediately sends an untracked KEYUP (or mouse button UP) to the target app so same-key KeyPress Tap pulses do not leave the key stuck down after the swallowed physical release; `restoreTrackedKeyboard` now sends KEYUP instead of KEYDOWN for session-held keys (`InputSimulator`, `MainWindow::onHotkeyHoldEnded`, `finishRunSession`).

## [0.8.86] - 2026-07-10

### Fixed

- Feature runs no longer clear a target game's own `ClipCursor` mouse confinement (e.g. League of Legends): `MouseCenterLock::releaseAll()` skipped `ClipCursor(nullptr)` when PIPBONG never engaged its lock; engage/release now saves and restores the pre-lock clip rect via `GetClipCursor`; `reconcileMouseLocksFromRunningSessions` only releases when a PIPBONG lock is active (`MouseCenterLock`, `MainWindow`).

## [0.8.85] - 2026-07-10

### Fixed

- Hold mode (**누를 동안**) sometimes kept running after the hotkey was released when the workflow used same-key KeyPress Tap (e.g. Hold **Q** + **Q 탭**): `pulseHeldKeyGap` no longer sends an extra synthetic KEYDOWN when the key is still physically down after the pulse (stale `GetAsyncKeyState` blocked hold-end recheck); hold release recheck retries up to 8×32 ms (`InputSimulator`, `HotkeyManager`).

## [0.8.84] - 2026-07-10

### Removed

- Reverted v0.8.79 startup “speed” work that deferred profile/project load, delay-loaded OpenCV, skipped live profile-icon EnumWindows, and deferred silent update check — F5 slowness was CodeLLDB, not app init (`MainWindow`, `main.cpp`, `CMakeLists.txt`, `ProfileManager`).

## [0.8.83] - 2026-07-10

### Added

- Always-applied Cursor rule `.cursor/rules/f5-build-and-run.mdc`: F5 must run **Build and Run** via unconditional `workbench.action.tasks.test` / `Start-Process`; empty `launch.json`; never gate F5 on `workspaceFolder =~`; success = terminal `Started PIPBONG.exe`.

### Changed

- AGENTS.md §3.1 / §8.8 / §13 and `ide-build-workflow.mdc` fully document the verified F5 path (v0.8.82); removed contradictory “optional CodeLLDB daily F5” wording; `ai-governance.mdc`, `build-policy.mdc`, `immediate-handover.mdc` point at the F5 rule.

## [0.8.82] - 2026-07-10

### Fixed

- F5 still launched CodeLLDB (blank terminal hang) because `when: workspaceFolder =~ /Sbm1\.0/i` often fails in Cursor so unbind/rebind were ignored. F5 is now **unconditional** `workbench.action.tasks.test` (Build and Run); `launch.json` has **no** debug configurations; workspace setting `pipbong.f5BuildAndRun` gates secondary bindings (`fix-pipbong-cursor-f5.ps1`, `.vscode/settings.json`).

## [0.8.81] - 2026-07-10

### Fixed

- F5 no longer waits many seconds after Build Release with a blank terminal: daily F5 runs task **Build and Run PIPBONG (Release)** (`Start-Process`, no CodeLLDB); `fix-pipbong-cursor-f5.ps1` rebinds F5 for workspace `Sbm1.0`; optional breakpoints use **Debug PIPBONG (Release)** only (`.vscode/launch.json`, AGENTS.md §3.1, `ide-build-workflow.mdc`).

## [0.8.80] - 2026-07-10

### Fixed

- Profile list icons no longer reset to the PIPBONG default after settings saves or restarts: `saveActiveProfileSettings` / `ProfileManager::saveSettings` preserve `linkedTargetProcessPath`; window-pick path updates keep an existing exe path when lookup fails; live target-window details re-persist the process path when missing (`MainWindow`, `ProfileManager`).

## [0.8.79] - 2026-07-10

### Changed

- Startup: show the main window first, then load profiles/project/library, registry sync, OpenCV/capture warmup, and silent update check on later event-loop ticks — first paint no longer waits on disk/network (`MainWindow::finishDeferredStartup`).
- OpenCV DLLs are delay-loaded (`/DELAYLOAD`) so process start does not map opencv_*.dll before the window appears (`CMakeLists.txt`).
- Profile list refresh no longer enumerates all desktop windows for icons on every load (uses stored process-path icons only).
- Default-profile constraint no longer rewrites `project.json` every launch when already clean (`ProfileManager::ensureDefaultProfileConstraints`).

## [0.8.78] - 2026-07-10

### Fixed

- Mouse jumping outside the game client after ImageFind: client-sized TargetWindow captures (ClientOnly / PrintWindow fallback) were mapped with DWM frame origin, pushing **직전 매칭** clicks into the title bar / outside the window. Mapping now uses `ClientToScreen` when haystack size matches the client; client clicks clamp to client bounds (`ScreenCapture::haystackTopLeftToPhysical`, `ImageFindBlock`, `ClickBlock`, `InputSimulator::clickAtClient`).

## [0.8.77] - 2026-07-10

### Fixed

- Hold mode stuck after releasing the key when using same-key KeyPress Tap: synthetic KEYUP left OS key state up while the finger was still down, so the real KEYUP never arrived. Same-key taps and loop-interval gaps now pulse UP→DOWN and leave the key down again so physical release ends Hold (`InputSimulator::pulseHeldKeyGap`, `sendKeyboardTap`).

## [0.8.76] - 2026-07-10

### Fixed

- Hold hotkey + same-key KeyPress Tap (e.g. **Q** hold + **Q 탭**): when the key is already down, taps now pulse UP → gap → DOWN → UP so the game sees discrete presses; loop-interval wait also releases the hold VK so the gap is felt in-game (`InputSimulator::sendKeyboardTap`, `ensureKeyReleased`, `MainWindow::scheduleRepeatIteration`).

### Removed

- Misleading warning dialog / run-log that claimed Hold + same-key KeyPress was impossible (`Feature::holdHotkeyConflictsWithWorkflowKeyPress`, `FeatureListPanel`, `MainWindow`).

## [0.8.75] - 2026-07-10

### Fixed

- Keyboard **탭** reliability in games: KeyPress taps now send hardware scancodes (`KEYEVENTF_SCANCODE`, `wVk=0`) with a short down→up hold (~35 ms) instead of a zero-duration VK-only `SendInput` batch that many titles miss intermittently (`InputSimulator`).

## [0.8.74] - 2026-07-10

### Added

- Warn when Hold hotkey VK matches a workflow KeyPress main key: games still see continuous physical hold via `GetAsyncKeyState`, so loop-interval gaps are not felt in-game; dialog on feature save + run-log warning (`Feature::holdHotkeyConflictsWithWorkflowKeyPress`, `FeatureListPanel`, `MainWindow`).

## [0.8.73] - 2026-07-10

### Fixed

- Hold mode + same-key KeyPress Tap (e.g. hotkey **Q** + workflow **Q 탭**): synthetic KEYUP cleared `GetAsyncKeyState`, so `isHoldBindingDown` / `reconcileHoldBindingDown` ended the session every loop and restarted as **루프 1** with no loop-interval gap. Hold continuation now trusts the LL-hook latch only; removed pre-interval reconcile (`HotkeyManager`, `MainWindow`).

## [0.8.72] - 2026-07-10

### Fixed

- Feature **루프 간격**: random mode with unset `0~0` bounds no longer always resolves to 0 ms — falls back to fixed `loopIntervalMs` when random min/max are both 0; swaps min/max when inverted (`Feature::resolvedLoopIntervalMs`).
- Feature edit **확인** now commits in-progress spin text (`interpretText`) for loop interval / repeat / cooldown fields, and seeds random min/max from the fixed value when switching to random with empty bounds (`FeatureEditDialog::tryAccept`).
- Log line **루프 간격 Nms 대기** before the inter-loop timer so the gap is visible in the run log (`MainWindow::scheduleRepeatIteration`).

## [0.8.71] - 2026-07-10

### Changed

- IDE run workflow restored to standard VS Code/C++ pattern: `.vscode/launch.json` **Run PIPBONG (Release)** (`lldb`/CodeLLDB on Cursor — `cppvsdbg` unsupported; `preLaunchTask`: **Build Release**); F5 uses **Debug: Start Debugging**; `scripts/fix-pipbong-cursor-f5.ps1` only overrides **Ctrl+Shift+B** (disables Cursor `glass.openBrowserTab`); `extensions.json` recommends **CodeLLDB** (`vadimcn.vscode-lldb`); CMake Tools remains off.

## [0.8.70] - 2026-07-10

### Changed

- Korean update log (`UpdateLog/update_log.md`) uses patch-decade blocks (e.g. `v0.8.60–0.8.69`); append within block or open new block at decade boundary; AGENTS.md §3.7, `changelog-versioning.mdc`, `scripts/regroup-update-log.py`; existing log regrouped from per-version headers.
- `scripts/fix-pipbong-cursor-f5.ps1` + AGENTS.md §3.1: when F5 is hijacked by CMake Tools (dual Cursor / other project), re-pin F5 to **Run PIPBONG (Release)** for workspace `Sbm1.0` only; `recover-ide-build.ps1` runs the fix script.
- IDE standards alignment: `CMakePresets.json` uses `$penv{VCPKG_ROOT}` + `CMakeUserPresets.json.example`; `CMAKE_EXPORT_COMPILE_COMMANDS`; tracked `.vscode/c_cpp_properties.json`; Debug build preset; AGENTS.md §3.1 standards table; `cmake-tools` recommended but daily workflow remains tasks+launch (`cmake.enabled: false`).
- F5 run fix: `tasks.json` **Build and Run PIPBONG (Release)** (no `cppvsdbg` / `preLaunchTask` hang); F5 keybinding runs task instead of `launch.json`; optional **Debug PIPBONG** via `cppdbg` when C/C++ extension installed.

## [0.8.69] - 2026-07-09

### Added

- User-facing Korean update log at `UpdateLog/update_log.md` (linked from `README.md`); backfilled v0.8.x and notable 0.7.x milestones in Korean.
- `scripts/sync-update-log.py` — drafts update log sections from AGENTS.md §11 (dev citation strip); output must be reviewed and rewritten in Korean before release.
- AGENTS.md §3.7 user-facing update log policy; `changelog-versioning.mdc` step for Korean log at version bump.

## [0.8.68] - 2026-07-09

### Added

- Anti–full-rebuild policy: `scripts/build-common.ps1` (stale `vcpkg-running.lock` + stuck cmake/vcpkg cleanup), `scripts/recover-ide-build.ps1` (one-click IDE recovery), always-applied `.cursor/rules/no-full-rebuild.mdc`; AGENTS.md §3.2 documents root cause and AI hard bans.

### Changed

- `scripts/build-release.ps1` sources `build-common.ps1`, builds `--target PIPBONG` only, never runs `cmake --preset` when `build/CMakeCache.txt` exists.
- Workspace `.vscode/settings.json`: full CMake Tools off (`configureOnEdit`, `ignoreCMakeListsChanged`, `useCMakePresets: never`, etc.); `.vscode/extensions.json` discourages `twxs.cmake`.
- Build policy rules (`build-policy.mdc`, `ide-build-workflow.mdc`, `ai-governance.mdc`, `changelog-versioning.mdc`) and AGENTS.md §3/§8.8/§13: AI task close uses `build-release.ps1` only — no raw `cmake --preset` / `cmake --build`.

## [0.8.67] - 2026-07-09

### Fixed

- Feature **루프 간격** now applies between workflow cycles for **N회 반복** as well as **무한 반복** / **누를 동안**: `RepeatCount` sessions use `scheduleRepeatIteration` (timer + `resolvedLoopIntervalMs`) instead of immediately launching the next loop (`MainWindow`, `FeatureEditDialog`).

### Changed

- **루프 간격** editor row is shown for **N회 반복** when repeat count is ≥2 (`Feature::supportsLoopInterval`, `FeatureEditDialog`).

## [0.8.66] - 2026-07-09

### Changed

- Target window detail panel: removed **더 보기** / **접기** toggle; process, HWND, bounds, client size, and monitor are always shown on two compact lines (`TargetWindowDetailPanel`).
- Workspace `.vscode/settings.json`: strengthened CMake Tools off (`configureOnOpen`, `automaticReconfigure`, hidden status bar) so daily build stays **Ctrl+Shift+B** incremental only.

## [0.8.65] - 2026-07-09

### Fixed

- Hold mode (**누를 동안**) sometimes kept looping after the hotkey was released: deferred physical key-up recheck when async state lags, `isHoldBindingDown` / `reconcileHoldBindingDown` verify Win32 key state (not hook flag alone), cancel pending loop-gap timers on every hold-end signal, and bump `holdRepeatGeneration` on user-input stop (`HotkeyManager`, `HotkeyBinding`, `MainWindow`).

## [0.8.64] - 2026-07-09

### Added

- Feature **루프 간격** for **무한 반복** and **누를 동안** modes: fixed or random ms delay between loop iterations (same 5 ms step as Wait blocks), configured in **기능 편집** with **고정** / **랜덤** switch (`Feature`, `FeatureEditDialog`, `MainWindow::scheduleRepeatIteration`, JSON `loopIntervalMs` / `loopIntervalRandomRange` / `loopIntervalMinMs` / `loopIntervalMaxMs`).

## [0.8.63] - 2026-07-09

### Changed

- Feature delete (toolbar, context menu, Delete key) no longer shows a confirmation dialog; removal is immediate with undo still available via Ctrl+Z (`FeatureListPanel`).

## [0.8.62] - 2026-07-09

### Added

- New feature **기능 편집** dialog pre-fills from the last confirmed feature settings (hotkey, run mode, user-input interrupt, ROI/trigger options, etc.); values persist in `QSettings` `ui/state/featureEdit/lastSettings_v1` and apply only when adding a feature with an empty name (`FeatureEditPrefs`, `FeatureListPanel`).

## [0.8.61] - 2026-07-09

### Added

- Feature **사용자 입력 시** option **영향 없음** (`UserInputInterruptMode::None`, JSON `userInputInterrupt: "None"`): physical keyboard/mouse-button input during a run does not pause or stop the workflow; interrupt hooks are not registered for that session (`FeatureEditDialog`, `MainWindow::syncUserInputInterruptForSession`, `UserInputInterruptMode`, `JsonSerializer`).

## [0.8.60] - 2026-07-09

### Fixed

- Feature library save/import now preserves the full feature snapshot: hotkey binding and all feature options (run mode, ROI/trigger/mouse settings, workflow blocks and loop regions) round-trip through library entries; profile import uses `duplicateAsNewInstance(true)` instead of clearing the hotkey (`Feature`, `FeatureLibraryManager`).

## [0.8.59] - 2026-07-09

### Added

- Main window global undo/redo shortcuts (`Ctrl+Z`, `Ctrl+Y`, `Ctrl+Shift+Z`) for profile list, feature list, and library list mutations by capturing/restoring workspace snapshots under a capped history (`MainWindow` global UI history snapshots).

### Changed

- Feature-list mutations now emit `mutationAboutToCommit` so the main window can snapshot state before add/edit/remove/reorder/toggle operations (`FeatureListPanel`).

## [0.8.58] - 2026-07-09

### Fixed

- Profile switch crash after repeated switches: detach `WorkflowEditorPanel` from the current feature via `prepareProjectUnload()` before replacing `m_project` (avoids use-after-free in `setFeature` run-feedback save); queue one deferred switch while a switch is in progress; skip foreground auto-switch during manual switch; clear stale feature-list selection id on profile change (`MainWindow`, `FeatureListPanel`).

## [0.8.57] - 2026-07-09

### Changed

- Workflow **키보드** / **딜레이** preview icons render at device-pixel-ratio (2×+) for crisp display on HiDPI; keycap and timer chrome refined (`WorkflowEditorPanel`, `BlockListWidget::CenterIconDelegate`).

## [0.8.56] - 2026-07-09

### Fixed

- Profile list icon no longer flickers when the linked target window is running vs not running: prefer persisted `linkedTargetProcessPath` exe icon over live window enumeration (`MainWindow::refreshProfileList`).

## [0.8.55] - 2026-07-09

### Added

- Workflow block list row height is adjustable by dragging the header bottom edge (same UX as the feature list), with shared min/max clamp in `UiResizeHandle` and persistence under `workflowBlockList/rowHeight` (`BlockListWidget`, `MainWindow`).

### Changed

- Feature list and workflow block list share `UiResizeHandle` row-height constants (`kMinListRowHeightPx` / `kMaxListRowHeightPx` / `clampListRowHeight`); feature list max row height raised to 64 to match (`FeatureListPanel`, `UiResizeHandle.h`, AGENTS.md §8.9).

## [0.8.54] - 2026-07-09

### Changed

- Default profile row no longer opens the profile edit dialog on double-click (`MainWindow`).

## [0.8.53] - 2026-07-09

### Changed

- Feature list **사용** toggle redesigned as a simple circular check (filled accent + white checkmark when on; thin outline ring when off) (`FeatureListPanel`).

## [0.8.52] - 2026-07-09

### Changed

- Workflow block preview icons for **키보드** and **딜레이** redesigned with sharper keycap/timer chrome (bevel, soft shadow, progress arc, clearer typography) (`WorkflowEditorPanel`).

## [0.8.51] - 2026-07-09

### Fixed

- Profile switching stutter: quiet save/load (no auto-save toast or project-load log), skip duplicate hotkey sync and full profile-list rebuild on switch failure, one-shot capture BitBlt warmup, and deferred center-pin sync after the new target HWND is ready (`MainWindow`, `RunWarmup`).

## [0.8.50] - 2026-07-09

### Changed

- Multi-select drag is unified across feature list and library: selected rows can be reordered as a block, and cross-panel drops (library ↔ feature list ↔ profile) copy all selected items (`ReorderableListWidget`, `FeatureDragMime` multi-id payload, `MainWindow` drop handlers).

## [0.8.49] - 2026-07-09

### Changed

- Default profile row simplified: the default profile no longer draws a separate name label, and the fixed-system pill now displays only **기본**; profile-drop feedback uses copy semantics (`ProfileListWidget`).
- All profile list rows use the same centered card style as the default profile (icon + name centered; default keeps the **기본** pill) (`ProfileListWidget`).
- Feature library drawer restyled to match: bordered toggle chip, rounded drawer surface, and centered card rows for library entries (`FeatureListPanel`, `FeatureLibraryListWidget`).

## [0.8.48] - 2026-07-09

### Changed

- Feature drag from one profile's feature list onto another profile now **copies** the feature into the target profile (with template copy) instead of moving it out of the source; library → profile drag also copies (`MainWindow::copyFeatureBetweenProfiles`, `onFeatureDroppedOnProfile`).

## [0.8.47] - 2026-07-09

### Changed

- Log panel redesigned as a terminal-style `LogPanelWidget`: dark background, monospace font, green default text, color-coded success/warning/error lines, timestamps, feature-name accent, and **지우기** button (`LogPanelWidget`, `MainWindow`).
- Workflow and app log messages rewritten in concise Korean for readability (`MainWindow`, `WorkflowRunner`, block execution messages).

## [0.8.46] - 2026-07-09

### Changed

- Unified resize/divider grab zones program-wide via `UiResizeHandle.h`: column dividers and in-cell horizontal drags use ±10 px; feature list header dividers widened from ±5 px; all registered `QSplitter` handles use 12 px width; frameless window resize border uses 10 px (`FeatureListPanel`, `BlockListWidget`, `UiStateManager`, `MainWindow`).

## [0.8.45] - 2026-07-09

### Changed

- Workflow block list preview column header renamed from **미리보기** to minimal **◻** with tooltip **블록 아이콘·썸네일 (클릭하여 편집)** (`BlockListWidget`).

## [0.8.44] - 2026-07-09

### Added

- Library drawer supports `Ctrl+클릭` / `Shift+클릭` multi-selection and `Delete` to remove multiple entries; context menu import/delete actions apply to all selected rows (`FeatureLibraryListWidget`, `FeatureListPanel`, `MainWindow::importLibraryEntries`, `onDeleteLibraryEntriesRequested`).

### Changed

- Library list refresh preserves multi-selection across panel updates (`FeatureListPanel::setLibraryEntries`).

## [0.8.43] - 2026-07-09

### Added

- Library drawer selection previews the selected library feature in the workflow panel without importing it; preview uses the library entry folder as the template base so ImageFind thumbnails resolve (`FeatureListPanel::libraryEntrySelected`, `FeatureLibraryManager::loadEntryFeature`, `MainWindow::onLibraryEntrySelected`).

### Changed

- Library workflow previews are read-only: feature-list selection is cleared while a library entry is selected, and workflow editing/reorder controls stay disabled until a normal profile feature is selected again (`MainWindow::refreshWorkflowEditor`, `updateRunUiState`).

## [0.8.42] - 2026-07-09

### Added

- Shared drag-reorder visuals (`ListDragVisuals`): lifted row pixmap follows the cursor during drag, dashed empty slot at the source row, OutBack snap-in settle animation on drop (`ReorderableListWidget`, `BlockListWidget`, `FeatureListPanel`).

### Changed

- Feature list, library drawer, profile list, and workflow block list all use the same pick-up / carry / drop feedback via `ListDragVisuals` (block list uses custom `QDrag` instead of default `QTableWidget::startDrag`).

## [0.8.41] - 2026-07-09

### Added

- Shared `ReorderableListWidget` base for list drag-reorder (insertion-line indicator, internal reorder signal, external drop hook) used by feature list, library drawer, and profile list (`src/ui/widgets/ReorderableListWidget.*`).

### Changed

- Feature library drawer supports drag-reorder; order persists in `featureLibrary/manifest.json` (`FeatureLibraryListWidget`, `FeatureLibraryManager::reorderEntries`, `MainWindow::onLibraryEntriesReordered`).
- Profile list internal reorder uses the same `ReorderableListWidget` policy instead of Qt `InternalMove` (`ProfileListWidget`, `MainWindow`).

## [0.8.40] - 2026-07-09

### Changed

- Default profile is always pinned to the top of the profile list, cannot be dragged, deleted, or renamed; display name is fixed to **기본** with a **시스템 고정** badge row style (`ProfileManager::pinDefaultProfileFirst`, `ProfileListWidget` delegate, `MainWindow::refreshProfileList`).
- Profile edit for the default profile shows read-only **기본** name and an informational dialog only — no rename, linked-program, or default-profile toggle (`ProfileEditDialog`).

## [0.8.39] - 2026-07-09

### Added

- Cross-panel feature drag-and-drop: drag features between the feature list, library drawer, and profile list using shared `FeatureDragMime` (`FeatureListWidget`, `FeatureLibraryListWidget`, `ProfileListWidget`, `FeatureListPanel`, `MainWindow::moveFeatureBetweenProfiles`, `importLibraryEntryToProfile`, `saveFeatureToLibraryFromDrag`); feature list → library saves a copy, library → feature list imports at the drop index, feature list → another profile moves the feature (with template copy), library → profile imports into that profile; disabled while any feature session is running.

## [0.8.38] - 2026-07-09

### Changed

- Feature library drawer expand/collapse now animates height smoothly (`QVariantAnimation`, OutCubic/InCubic, 220 ms open / 160 ms close) instead of snapping visible; list content height is item-count based (max 150 px) with a short resize when entries change (`FeatureListPanel`).

## [0.8.37] - 2026-07-09

### Fixed

- Workflow block list column resize handles: custom `BlockListHeaderView` widens header divider hit zone to ±10 px (was ~4 px) so the split-arrow cursor and drag resize are easier to grab on narrow columns (`BlockListWidget`).
- ImageFind **기준/감지** threshold drag: hit test uses the cell visual rect with ±10 px horizontal slack instead of strict `columnAt`, so horizontal resize cursor and drag work more reliably on tight column layouts (`BlockListWidget::imageFindScoreColumnAt`).

## [0.8.36] - 2026-07-09

### Changed

- Target window panel action controls redesigned as a single compact toolbar row: **지정** / **목록** / **표시** chip-style `QToolButton`s (22 px height, 11 px label) with **중앙 고정** as a matching checkable toggle on the right; detail card sits below the toolbar (`MainWindow`).

## [0.8.35] - 2026-07-09

### Added

- Feature library drawer: collapsible **라이브러리 (N)** section at the bottom of the feature list panel lists saved library entries inline; double-click or context menu **현재 프로필로 가져오기** imports an entry, context menu **라이브러리에서 삭제** removes it (with confirmation); expand state persists in `QSettings` (`FeatureListPanel`, `FeatureLibraryManager::removeEntry`, `MainWindow::refreshFeatureLibraryPanel`).

## [0.8.34] - 2026-07-09

### Changed

- Per-profile target-window binding persists across restarts and when the linked program is not running: `linkedTargetProcessPath` in `profile-settings.json` keeps the program icon in the profile list; the target-window panel shows saved title/process with **● 미실행** instead of a blank pick prompt; window pick updates in-memory profile binding immediately (`ProfileManager`, `MainWindow`, `TargetWindowDetailPanel`).

## [0.8.33] - 2026-07-09

### Changed

- Global default profile: target-window panel shows a **전역 기본 프로필** info card with **시스템 고정** badge instead of an empty pick prompt; **창 지정** / **창 목록** / **창 표시** / **화면 중앙 고정** are disabled with an explanatory tooltip; profile list suffix updated to **(전역 기본)** (`TargetWindowDetailPanel`, `MainWindow`).

## [0.8.32] - 2026-07-08

### Fixed

- 기능 목록이 Windows 리스트처럼 `Ctrl+클릭`/`Shift+클릭` 다중 선택을 지원하도록 `ExtendedSelection`으로 바뀌었고, 다중 선택 상태에서 `Delete`는 선택된 여러 기능을 한 번에 삭제합니다. 다중 선택일 때는 드래그 재정렬을 막아 기존 단일행 재정렬 UX와 충돌하지 않도록 했습니다 (`FeatureListWidget`, `FeatureListPanel`).

## [0.8.31] - 2026-07-08

### Changed

- 대상 창 패널(프로세스/클래스/모니터 정보) 기본 표시를 더 컴팩트하게 줄이기 위해 3번째(모니터) 줄을 기본 접힘 처리하고, 글자/여백/버튼 높이를 축소했습니다 (`TargetWindowDetailPanel`, `MainWindow`).

## [0.8.30] - 2026-07-08

### Added

- Global feature library: save a feature from any profile into `featureLibrary/` (including referenced ImageFind template PNGs) and import it into other profiles via a picker dialog (`FeatureLibraryManager`, `FeatureLibraryDialog`, `FeatureListPanel`, `MainWindow`).

## [0.8.29] - 2026-07-08

### Changed

- Main window target-window panel layout refreshed for clarity: action buttons are grouped into a cleaner top command row, the center-pin option is separated into a secondary row, and the target info card now uses a stronger grouped surface (`MainWindow`).
- `TargetWindowDetailPanel` now presents the active window in a more readable card layout with a prominent title, state badge, and wrapped metadata lines for process, HWND, bounds, client size, and monitor details (`TargetWindowDetailPanel`).

## [0.8.28] - 2026-07-08

### Changed

- Profile auto-switch no longer re-reads each profile `project.json` on every 250 ms foreground poll, and profile target-window bindings are cached in memory after load/update (`ProfileManager`).
- Active-profile switching no longer rebuilds the entire profile list on every switch; the current row is updated in place instead, and profile-list icon resolution enumerates desktop windows only once per full list refresh (`MainWindow`).

## [0.8.27] - 2026-07-08

### Added

- Profile auto-switch: polls the foreground top-level window every 250 ms and switches to the profile whose linked target-window title best matches (longest substring wins); unmatched windows fall back to the default profile; PIPBONG foreground keeps the current profile (`ProfileManager::profileIdForForegroundTitle`, `MainWindow::syncProfileToForegroundWindow`).

## [0.8.26] - 2026-07-08

### Changed

- Default profile always runs without a designated target window: `targetWindowTitle` is cleared and `runWithoutTargetWindow` is enforced on startup, when setting default, and when creating the initial profile; profile edit hides the linked-program section for the default profile (`ProfileManager`, `ProfileEditDialog`, `MainWindow`).

## [0.8.25] - 2026-07-08

### Changed

- Profile row drag is now more direct: pressing a profile row immediately makes it the active drag candidate, so users can grab-and-drag in one motion without first pre-selecting the row (`ProfileListWidget`, `MainWindow`).

## [0.8.24] - 2026-07-08

### Changed

- Setting a profile as **default** now forces global/no-window behavior for that profile: clears `targetWindowTitle` and turns on profile-scoped `runWithoutTargetWindow`, so the default profile runs across windows without requiring target-window designation (`MainWindow`, `ProfileManager`, `ProgramSettings`).

## [0.8.23] - 2026-07-08

### Added

- Profile list supports drag-and-drop reordering; dropped order is persisted to `profiles/manifest.json` so profile order remains stable across restarts (`MainWindow`, `ProfileManager`).

## [0.8.22] - 2026-07-08

### Changed

- Double-clicking a profile row now opens the same profile edit dialog as the **편집** button for faster profile metadata edits (`MainWindow`, profile list signal wiring).

## [0.8.21] - 2026-07-08

### Added

- Profile edit dialog: rename a profile, set its linked target program title, and choose exactly one user-selected default profile that opens on startup (`ProfileEditDialog`, `ProfileManager`, `MainWindow`).

### Changed

- Profile list now labels the default profile as **(기본)** and includes default-profile status in the item tooltip (`MainWindow`).

## [0.8.20] - 2026-07-08

### Changed

- Feature hotkey execution is suppressed while PIPBONG itself is foreground-focused; additionally, opening **프로그램 설정** now holds a `FeatureHotkeyGateScope` so hotkeys cannot start features while settings are being edited (`MainWindow`, `FeatureHotkeyGate`).

## [0.8.19] - 2026-07-08

### Changed

- Profile panel border cleanup: removed the `QGroupBox` outer frame around the profile list area and kept the list background transparent/borderless so no white outline remains (`MainWindow`, `profileListGroup`, `profileListView` style).

## [0.8.18] - 2026-07-08

### Changed

- Profile panel button label updated from **이름** to **편집** for clearer intent when renaming profile metadata (`MainWindow`).

## [0.8.17] - 2026-07-08

### Changed

- Profile list visual chrome: removed the default white list frame/border and kept a clean borderless profile list surface in the profile panel (`MainWindow`, `profileListView` style).

## [0.8.16] - 2026-07-08

### Changed

- Profile panel can be resized narrower: profile action buttons are stacked vertically with width-ignored sizing, and the profile column minimum width/initial splitter width were reduced so users can shrink the profile pane further (`MainWindow`).

## [0.8.15] - 2026-07-08

### Added

- Profile system: left-side profile list next to the feature list; only the active profile's features and hotkeys run, with unlimited profiles stored under `profiles/{profileId}/project.json` and live target-program icons when the target window is present (`ProfileManager`, `MainWindow`).
- Profile-scoped execution options saved in `profile-settings.json`: auto-select running feature, target-window center pin, ImageFind capture mode, and run-without-target-window (`ProgramSettings::ProfileSettings`, `ProfileManager`, `ProgramSettingsDialog`).

### Changed

- Legacy single auto-save project migrates into the default profile on first profile-system startup; active profile switches stop running sessions, save current project/settings, load the selected profile, and resync hotkeys (`ProfileManager`, `MainWindow`).

## [0.8.14] - 2026-07-08

### Added

- Per-feature **사용** toggle in the feature list (checkbox column): disables hotkeys, run button, and execution for that feature; persisted as feature JSON `enabled` (`FeatureListPanel`, `FeatureEditDialog`, `MainWindow`, `HotkeyManager`).

### Changed

- Disabling a feature while it is running stops the active session immediately (`FeatureListPanel::featureEnabledChanged`, `MainWindow::onFeatureEnabledChanged`).

## [0.8.13] - 2026-07-08

### Changed

- Program settings dialog: checkbox option descriptions shown as inline `HintLabel` text below each option instead of hover tooltips (`ProgramSettingsDialog`).

## [0.8.12] - 2026-07-08

### Added

- Program settings **창을 지정하지 않은 상태에서도 동작**: when enabled, feature runs proceed without **창 지정**; ImageFind **대상 창** search area falls back to full screen when no target HWND is available (`program/runWithoutTargetWindow`, `ProgramSettings`, `ProgramSettingsDialog`, `ScreenCapture`, `MainWindow`, `ImageFindBlock`).

### Changed

- Feature run start now requires a resolvable target window unless **창을 지정하지 않은 상태에서도 동작** is enabled (`MainWindow::startFeatureRun`, `ScreenCapture::hasResolvableTargetWindow`).

## [0.8.11] - 2026-07-08

### Fixed

- Concurrent hold hotkeys (e.g. **Q** + **W**): `UserInputInterruptMonitor` now treats **any registered project feature hotkey** as non-interrupting input (not only already-running sessions), so pressing the second hold key no longer stops the first feature before its session starts (`UserInputInterruptMonitor`, `HotkeyManager::matchesAnyRegisteredFeatureHotkey`, `MainWindow`).
- Hold hotkey release ignores spurious key-up events while `GetAsyncKeyState` still reports the key down (keyboard rollover when pressing adjacent hold keys together), so the first hold feature no longer receives `hotkeyHoldEnded` when a second hold key is pressed (`HotkeyManager`).

## [0.8.10] - 2026-07-08

### Fixed

- Holding two feature hotkeys at once (e.g. **Q** and **W** both in **누를 동안** mode) no longer stops the first feature when the second key is pressed: `UserInputInterruptMonitor::notifyPhysicalInput` now ignores physical input that matches the hotkey of **any** currently running feature, not only the owning session, so concurrent hold features keep running independently (`UserInputInterruptMonitor`).

## [0.8.9] - 2026-07-08

### Changed

- Multiple features can run concurrently: each feature keeps its own `FeatureRunSession` / `WorkflowEngine` worker; hold hotkeys for different features start and stop independently without blocking one another (`MainWindow`, `HotkeyManager` integration unchanged).
- Mouse-center / position lock is reconciled across all active sessions when any session ends or trigger preemption pauses others, so one feature stopping no longer clears another feature's clip (`MainWindow::reconcileMouseLocksFromRunningSessions`).

### Fixed

- Stale or winding-down run sessions no longer block starting the same feature again or a second hold hotkey while loop iterations are between runs (`MainWindow::isFeatureSessionActive`, `startFeatureRun`, `onHotkeyHoldStarted`).

## [0.8.8] - 2026-07-08

### Changed

- Program settings **템플릿 매칭 캡처** group: beginner-friendly combo labels (**기본 — 화면 그대로** / **창 안만 — 커서·표시 제외**) and live `HintLabel` description per selection (`ProgramSettingsDialog`).

## [0.8.7] - 2026-07-07

### Added

- Program settings option **템플릿 매칭 캡처 방식**: choose between **기본(화면 우선, 호환성 높음)** and **클라이언트 창만 캡처(순수 캡처 우선)**; persisted in `program/imageFindCaptureMode` (`ProgramSettings`, `ProgramSettingsDialog`).

### Changed

- `ScreenCapture::captureSearchAreaForImageFind(TargetWindow)` now respects `program/imageFindCaptureMode`: default `Hybrid` keeps current screen BitBlt-first behavior, while `ClientOnly` prioritizes target client-window capture (`ScreenCapture`).

## [0.8.6] - 2026-07-06

### Added

- Title bar **도움말** menu with **PIPBONG 도움말** (quick-start sections) and **PIPBONG 정보** About dialog (`AppHelpDialog`, `MainWindow`).

## [0.8.5] - 2026-07-05

### Added

- **대상 창** panel **화면 중앙 고정** checkbox: keeps the designated target window centered on its current monitor (200 ms sync, DWM bounds, `program/pinTargetWindowToScreenCenter`, `TargetWindowCenterPin`, `MainWindow`).

## [0.8.4] - 2026-07-05

### Added

- Feature **기능 편집** option **다른 조합키와 함께 눌러도 실행**: per-feature opt-in loose hotkey modifier match (`hotkeyAllowExtraModifiers` JSON, `Feature`, `FeatureEditDialog`, `HotkeyBinding::modifiersMatch`, `HotkeyManager`, `JsonSerializer`).

## [0.8.3] - 2026-07-05

### Fixed

- **기능 편집** hotkey capture (`입력 대기 중...`) no longer triggers other features bound to the same key: `FeatureHotkeyGateScope` is held for the capture session (`FeatureEditDialog`, `HotkeyCaptureDialog`, `FeatureHotkeyGate`).

## [0.8.2] - 2026-07-04

### Changed

- **텍스트** block now types the configured string into the target app at run time (`InputSimulator::sendText`, Enter/Tab for newlines and tabs) instead of acting as a workflow memo/log-only note; editor copy updated (`TextBlock`, `TextEditor`).

## [0.8.1] - 2026-07-04

### Changed

- User-facing key labels use **Enter** instead of Qt's **Return** (feature hotkeys, keyboard block editor/summary, workflow key icons); text block hint mentions **Enter** for line breaks (`HotkeyBinding`, `KeyPressEditor`, `TextEditor`, `HotkeyBindingIcon`, `WorkflowEditorPanel`).

## [0.8.0] - 2026-07-04

### Added

- Workflow **텍스트** block (`Text` JSON): multi-line text editor; at run time types the configured UTF-8 string into the target app; legacy `"Comment"` blocks load as `Text` (`TextBlock`, `TextEditor`, `BlockFactory`, `BlockEditorDialog`, `WorkflowEditorPanel`).

## [0.7.81] - 2026-07-04

### Changed

- **기능 추가** opens **기능 편집** with an empty name field (placeholder **기능 이름** only) and keyboard focus so typing starts immediately; cancel removes the unsaved new feature (`FeatureListPanel`, `FeatureEditDialog`).

## [0.7.80] - 2026-07-04

### Fixed

- Feature hotkeys no longer fire when extra Ctrl/Alt/Shift modifiers are held: `HotkeyBinding::modifiersMatch` requires an exact modifier match (e.g. **F4** alone does not trigger on **Alt+F4**) (`HotkeyBinding`, `HotkeyManager`).

### Changed

- Reverted v0.7.59 loose hotkey modifier policy — keyboard and mouse feature bindings now require Ctrl/Alt/Shift to match the binding exactly at runtime.

## [0.7.79] - 2026-07-04

### Added

- Configurable **보정 영역 (템플릿 대비)** % for ROI correction on loop 2+ (default 110%, range 50–300%, 5% step): per ImageFind block when per-block ROI correction is used, or in **기능 편집** when **전체 ROI 보정** is on (`roiCorrectionExpandPercent` JSON on feature and block, `ImageFindEditor`, `FeatureEditDialog`, `ExecutionContext`).

## [0.7.78] - 2026-07-04

### Changed

- ImageFind ROI units unified to **target-window percent** (0–100 of DWM bounds): user ROIs, ROI correction session cache, and `ScreenCapture::captureRegionFromPercent` all resolve via `resolveWindowPercentRegion`; legacy absolute-pixel `customRegions`, pixel-offset anchored JSON, and `ScreenPercent` virtual-desktop % auto-migrate on load (`ImageFindBlock`, `ExecutionContext`, `ScreenCapture`, `ImageFindEditor`, `MainWindow`).

## [0.7.77] - 2026-07-04

### Changed

- Agent policy: **every version bump at task close** must include GitHub **backup** (`git push origin main`) and **release** (`scripts/create-github-release.ps1`); documented in AGENTS.md §3.6, §9, §10 and `.cursor/rules/changelog-versioning.mdc`, `build-policy.mdc`, `ai-governance.mdc`, `immediate-handover.mdc`.

## [0.7.76] - 2026-07-04

### Changed

- Anchored ImageFind ROI storage switched from window pixel offset to **window-relative percent** (0–100 of target DWM bounds) so ROI follows both window move and resize (`ScreenCapture::resolveWindowPercentRegion`, `ImageFindBlock::customRegionsWindowPercent`, `ImageFindEditor`); legacy anchored pixel-offset JSON auto-migrates on load.

## [0.7.75] - 2026-07-03

### Changed

- Feature **대상 창 중앙 마우스 고정** and **마우스 위치 잠금** now anchor to the target window and refresh while the window moves (`MouseCenterLock`, `MainWindow`, `FeatureRunSession`).
- ImageFind **탐색 ROI** picked or edited with a configured target window is stored relative to that window (`customRegionsAnchoredToTargetWindow` JSON, `ScreenCapture`, `ImageFindBlock`, `ImageFindEditor`); workflow capture, ROI flash overlay, and match test resolve to physical pixels each poll.
- Mouse block editor labels/tooltips: **화면 중앙** → **대상 창 중앙** (`ClickEditor`).

## [0.7.74] - 2026-07-03

### Changed

- Interactive update check **현재 최신 버전입니다** feedback is now a 3 s title-bar transient status instead of a modal OK dialog (`UpdateChecker`, `MainWindow::onUpdateCheckFinished`).

## [0.7.73] - 2026-07-03

### Changed

- Main window bottom **업데이트** button stays enabled on **vX - 최신 버전입니다**; click re-runs an interactive GitHub update check (`MainWindow::onUpdateButtonClicked`, `refreshUpdateButtonState`).

## [0.7.72] - 2026-07-03

### Added

- Program settings **주기적으로 업데이트 확인** toggle and **확인 간격** (분) control: background GitHub update-check frequency is now configurable (1–1440 minutes) or fully disabled; persisted as `program/updateCheckIntervalMinutes` and applied live when settings change (`ProgramSettings`, `ProgramSettingsDialog`, `MainWindow::applyUpdateCheckInterval`).

## [0.7.71] - 2026-07-03

### Fixed

- In-app update restart: close the download progress dialog before shutdown, defer quit until the event loop is idle, hide the tray icon and main window, then `QApplication::exit(0)` so `PIPBONGUpdater` can replace files and relaunch (`UpdateChecker`, `MainWindow`).
- `PIPBONGUpdater`: wait until the main process actually exits (retry `OpenProcess` instead of assuming exit on failure), add a short post-exit delay before copying files, skip redundant `runas` when already elevated, and retry launch a few more times (`src/updater/main.cpp`).

## [0.7.70] - 2026-07-03

### Added

- Mouse block feature-run option **기능이 켜져 있는 동안 마우스 위치 잠금**: clips the physical cursor to the feature-start cursor position during the run session, with trigger preemption release/resume support and JSON `lockMouseToCurrentPositionDuringRun` (`MouseCenterLock`, `Feature`, `ClickEditor`, `MainWindow`, `JsonSerializer`).

## [0.7.69] - 2026-07-03

### Fixed

- Feature stop, pause, loop end, and shutdown now release PIPBONG-held mouse buttons (Click/KeyPress **누름**) in addition to tracked keyboard keys (`InputSimulator`, `ExecutionContext`, `MainWindow`, `WorkflowEngine`).

## [0.7.68] - 2026-07-03

### Fixed

- Feature list feature name text unreadable on some Windows dark-theme machines: derive name color from row `Base` luminance instead of stale `QPalette::Text` (`UiThemeColors::primaryContentTextColor`, `FeatureListPanel`).

## [0.7.67] - 2026-07-03

### Added

- ImageFind **이전 복귀** activation: purple glass pulse on both the failing block and the previous template-matching block jumped to (`BlockListWidget`, `WorkflowRunner`, `WorkflowEngine`, `MainWindow`).

## [0.7.66] - 2026-07-03

### Added

- Program settings **새 버전 감지 시 자동 업데이트** (`program/autoInstallUpdates`): silent GitHub update checks automatically start download/install when a newer release is detected; if workflow sessions are running, installation is deferred until all sessions stop (`ProgramSettings`, `ProgramSettingsDialog`, `MainWindow`).

## [0.7.65] - 2026-07-03

### Added

- Trigger mode preemption: when a trigger fires while other features are running, those sessions pause in place (workflow `ExecutionContext` pause), release **마우스 중앙 고정** temporarily, then resume from the same point after the trigger action; cursor is restored to the pre-trigger position so trigger mouse blocks do not affect the preempted run (`MainWindow`, `FeatureRunSession`).

## [0.7.64] - 2026-07-03

### Added

- Feature **트리거 모드** run mode: monitors only the first workflow ImageFind block with templates; on match runs the full workflow once, then waits `triggerCooldownMs` before monitoring again; hotkey or feature run button toggles the armed session (`FeatureRunMode::Trigger`, `MainWindow`, `WorkflowRunner`, `ImageFindBlock`, `FeatureEditDialog`, JSON `triggerCooldownMs`).

## [0.7.63] - 2026-07-03

### Added

- ImageFind block **템플릿 색상** option in **매칭 설정**: **자동** / **흑백** / **컬러** controls whether grayscale haystack filtering runs during workflow and match test (`templateColorMode` JSON, `ImageMatcher`, `ImageFindBlock`, `ImageFindEditor`).

## [0.7.62] - 2026-07-03

### Added

- Feature option **기능이 켜져 있는 동안 마우스를 화면 중앙에 고정** in the mouse block editor; clips the physical cursor to the virtual-screen center for the feature run session via `MouseCenterLock` (`Feature`, `ClickEditor`, `MainWindow`, JSON `lockMouseToScreenCenterDuringRun`).

## [0.7.61] - 2026-07-03

### Fixed

- **창 지정** pick mode title-bar hint ("대상 창을 클릭하세요…") now clears when pick completes or is cancelled instead of reappearing after the transient status expires (`MainWindow`).

## [0.7.60] - 2026-07-03

### Fixed

- **창 목록** picker now shows a pulsing border on the selected window while browsing the list, and plays the selection wave animation on the chosen HWND after confirm (no longer depends on title-based window lookup during overlay ticks; `TargetWindowHighlightOverlay`, `MainWindow`).

## [0.7.59] - 2026-07-03

### Changed

- Feature global hotkeys: keyboard bindings now use a low-level hook (same path as **누를 동안** / hold) instead of relying only on `RegisterHotKey`/`WM_HOTKEY`; `RegisterHotKey` + host `WM_HOTKEY` handler remain as fallback when hook install fails (`HotkeyManager`, `MainWindow`).
- Keyboard/mouse hotkey modifier matching allows extra held modifiers (e.g. accidental Shift on laptops) when they are not part of the binding (`HotkeyBinding::modifiersMatch`).

### Fixed

- Hotkey host window handles `WM_HOTKEY` directly in its Win32 proc so Qt message-filter gaps on some systems no longer drop registered hotkeys (`HotkeyManager`).

## [0.7.58] - 2026-07-03

### Changed

- Title bar icon easter egg: exit animation bounces smaller and flies back into the title bar icon instead of fading out; max size increased to ~94% of screen short edge; anchor tracks the badge widget (`TitleBarIconEasterEgg`, `CustomTitleBar`).

## [0.7.57] - 2026-07-03

### Changed

- Custom title bar left app icon enlarged from 22×22 to 30×30 px to better fill the title bar height (`CustomTitleBar`).

## [0.7.56] - 2026-07-03

### Fixed

- Title bar **항상 위** checkbox no longer clips its bottom border: slightly taller title bar (42 px), balanced bottom margin, and explicit indicator sizing (`CustomTitleBar`).

## [0.7.55] - 2026-07-03

### Added

- Feature **기능 편집** option **마우스 위치 복귀**: when enabled, restores the cursor to its screen position at workflow start when the feature run session ends (`Feature`, `FeatureEditDialog`, `JsonSerializer`, `FeatureRunSession`, `MainWindow`).

## [0.7.54] - 2026-07-03

### Added

- ImageFind **매칭 테스트** overlay hit labels now show capture + matching duration in ms beside the confidence score (e.g. `0.92 · 48 ms`) (`ImageFindBlock::testMatchTemplates`, `MatchTestOverlay`, `ImageFindEditor`).

## [0.7.53] - 2026-07-03

### Added

- **창 지정** pick mode now cancels on right-click as well as Esc, and successful target selection plays a center-out wave fill animation across the target window (`WindowPicker`, `TargetWindowHighlightOverlay`, `MainWindow`).

## [0.7.52] - 2026-07-03

### Added

- **창 목록** picker now shows each visible window with its process icon and flashes the selected target window border after confirmation (`MainWindow`, `TargetWindowHighlightOverlay`).

## [0.7.51] - 2026-07-03

### Added

- Title bar app icon easter egg: clicking the left PIPBONG icon pops a giant bouncing app icon over the current screen, then fades it out (`CustomTitleBar`, `TitleBarIconEasterEgg`).

## [0.7.50] - 2026-07-03

### Added

- `README.md` GitHub landing page (Korean): logo, badges, feature highlights, install and quick-start, collapsible build section, links to `AGENTS.md`. AGENTS.md documents README as the only user-facing doc exception to the single-document policy.

## [0.7.49] - 2026-07-03

### Added

- **창 지정** pick mode: hovering a top-level window shows a pulsing sky-blue border on that window; overlay follows the cursor target and dismisses on click, Esc, or cancel (`WindowPickerHoverOverlay`, `WindowPicker`).

## [0.7.48] - 2026-07-03

### Fixed

- In-app update now reliably restarts PIPBONG after install: updater skips overwriting its own running executable, retries launch with admin elevation when **항상 관리자 권한으로 실행** is enabled, and the main app forces a full quit (not tray hide) before the updater runs (`PIPBONGUpdater`, `UpdateChecker`, `MainWindow`).

## [0.7.47] - 2026-07-03

### Changed

- Workflow panel title keeps the last loop duration and session average after a run stops; values persist when switching features and clear only when a new run starts (`MainWindow`, `WorkflowEditorPanel`).

## [0.7.46] - 2026-07-03

### Added

- Program settings: **항상 관리자 권한으로 실행** sets Windows `RUNASADMIN` compatibility for the current `PIPBONG.exe` path; optional immediate elevated relaunch after enabling (`WindowsRunAsAdmin`, `ProgramSettings`, `ProgramSettingsDialog`, `MainWindow`).

## [0.7.45] - 2026-07-03

### Added

- Program settings: **Windows 시작 시 PIPBONG 자동 실행** registers the app in the current-user Windows Run key (`ProgramSettings`, `WindowsLaunchAtStartup`, `ProgramSettingsDialog`).
- Program settings: **닫기 시 트레이로 최소화** keeps PIPBONG running in the notification area when the window is closed (X); tray menu **열기** / **종료**; bottom **종료** and **파일 → 종료** still fully quit (`MainWindow`, `ProgramSettings`).

## [0.7.44] - 2026-07-03

### Added

- Workflow block list: **이전 복귀** and **재시도** columns show per-run activation counts for ImageFind **매칭 실패 시 바로 이전 템플릿 매칭 블록으로 돌아감** and **바로 다음 동작 후 다시 감지 시도** options; counts persist when switching features during a run (`ExecutionContext`, `WorkflowRunner`, `BlockListWidget`, `WorkflowEditorPanel`, `MainWindow`).

## [0.7.43] - 2026-07-02

### Fixed

- Calculator **수식 만들기** no longer crashes on open: operand rows are created only after the preview widgets exist, and `rebuildFormulaPreview` guards against uninitialized controls (`FormulaBuilderDialog`).

## [0.7.42] - 2026-07-02

### Added

- Calculator spreadsheet: selecting a formula cell now highlights referenced input cells with a gentle pulsing overlay so dependencies are visible at a glance (`CalculatorDialog`, `FormulaEvaluator`, `SpreadsheetCellDelegate`).

## [0.7.41] - 2026-07-02

### Changed

- Calculator: long inline hint text removed; **도움말** button opens a formatted help dialog with sectioned bullet lists (`CalculatorDialog`).

## [0.7.40] - 2026-07-02

### Added

- Main window bottom-left **업데이트** button: silent GitHub check on startup and every 5 minutes; shows **vX 버전으로 업데이트** when a newer release exists, otherwise disabled **vX - 최신 버전입니다** (`MainWindow`, `UpdateChecker`).

### Changed

- In-app update checker uses a persistent `UpdateChecker` with silent vs interactive modes; GitHub API requests send `Accept: application/vnd.github+json` (`UpdateChecker`, `MainWindow`).

## [0.7.39] - 2026-07-02

### Added

- Calculator spreadsheet undo/redo: **Ctrl+Z** / **Ctrl+Y** (and **Ctrl+Shift+Z**) restore sheet edits including cell values, borders, colors, row/column insert/delete, cell moves, currency binding, and formula-builder apply; up to 100 steps (`SpreadsheetModel`, `CalculatorDialog`, `FormulaBuilderDialog`).

## [0.7.38] - 2026-07-02

### Changed

- Calculator **시세 연동** picker: dedicated **즐겨찾기** section at the top (separate from category list) shows base-currency-relative rates beside item names; removed duplicate favorites category from the combo (`CurrencyPickerDialog`, `CalculatorDialog`).

## [0.7.37] - 2026-07-02

### Added

- Main window target panel: added **창 목록** button under **창 지정** to pick the target from currently visible top-level desktop windows (`MainWindow`).

### Changed

- Window-list picker dialog now shows each window as `[HWND] process.exe - window title`, supports refresh, preselects the current target window, and accepts double-click to apply quickly (`MainWindow`, `ScreenCapture::queryWindowInfo`).

## [0.7.36] - 2026-07-02

### Changed

- GitHub: unified source and releases into single public repo **`Baegovda/PIPBONG`**; in-app update and `create-github-release.ps1` now target that repo instead of **`PIPBONG-releases`** (`PipbongVersion.h.in`, `UpdateChecker`, scripts, AGENTS.md §3.6).

## [0.7.35] - 2026-06-29

### Added

- Calculator **행 삭제** / **열 삭제** (toolbar + context menu): remove selected row/column range; cell data, borders, colors, and formula references shift up/left; refs to deleted cells become `#REF!` (`SpreadsheetModel`, `FormulaEvaluator`, `CalculatorDialog`).

### Changed

- `create-github-release.ps1`: after publishing a new release on **`Baegovda/PIPBONG-releases`**, deletes all older releases so only the latest is visible on the releases page.

## [0.7.34] - 2026-06-29

### Changed

- Release packaging: staged **`dist/PIPBONG/`** folder with `README.txt`, `VERSION.txt`, **`PIPBONG 실행.bat`**, Qt plugin subfolders, and pruned runtime DLLs; ZIP root is **`PIPBONG/`** (`package-release.ps1`, `deploy-qt.ps1`).
- In-app update: `PIPBONGUpdater --install-zip` strips a single top-level folder from release ZIPs before copying into the install directory (`src/updater/main.cpp`).

## [0.7.33] - 2026-06-29

### Changed

- Distribution model: **dynamic DLL layout** only — removed static single-exe preset (`PIPBONG_STATIC_BUILD`, `build-static/`, `cmake --preset static`); `deploy-qt.ps1` also copies vcpkg runtime DLLs; `package-release.ps1` ships `dist/PIPBONG-win64.zip` (`CMakeLists.txt`, `CMakePresets.json`, `scripts/*`).
- In-app update: downloads `PIPBONG-win64.zip` and installs with `PIPBONGUpdater --install-zip` (`PipbongVersion.h.in`, `UpdateChecker`, `src/updater/main.cpp`, `create-github-release.ps1`).
- Build policy rule renamed `.cursor/rules/build-policy.mdc` (replaces `static-single-exe-build.mdc`); AGENTS.md §3 distribution docs updated.

### Removed

- Static single-exe build path and `dist/PIPBONG.exe`-only release workflow.

## [0.7.32] - 2026-06-29

### Removed

- Prior-install data migration from **SuckbongMachine** / **poez** app folders (`Application` — no `migratePriorProjectFiles` / `migratePriorSettings`).
- One-off dev scripts: `probe-poeninja-types.py`, `scrape-poeninja-html.py`, `scrape-poeninja-js.py`, `list-unmapped-ko.py`, `patch-unmapped-ko.py`.
- Local build artifacts: `build/`, `build-static/`, `build-clangd/`, `dist/` (regenerated on next build).

### Changed

- **AGENTS.md** §4/§5.7/§7: drop obsolete prior-install and removed block-type (`Loop`, `Comment`) JSON docs.
- GitHub source repository **`Baegovda/PIPBONG`** visibility set to **public**; **`v0.7.32`** published to **`Baegovda/PIPBONG-releases`** (`PIPBONG.exe`, `PIPBONGUpdater.exe`).

## [0.7.31] - 2026-06-29

### Added

- Calculator per-cell base currency override: **셀 기준 화폐** / **셀 기준 화폐 초기화** toolbar buttons and context menu; global **기준 화폐** combo unchanged as default; ApiRef values and formula references convert using each cell's effective base; persisted in sheet JSON v4 `cellBaseCurrencies` (`SpreadsheetModel`, `CalculatorDialog`, `CurrencyPickerDialog`).

## [0.7.30] - 2026-06-29

### Added

- Calculator **행 추가** / **열 추가** buttons (toolbar + cell context menu): insert a blank row or column at the selected position; cell data, borders, colors, and formula references (`A1` etc.) at or after the insertion point shift automatically (`SpreadsheetModel`, `FormulaEvaluator::shiftFormulaReferencesAtOrAfter`, `CalculatorDialog`).

## [0.7.29] - 2026-06-29

### Changed

- Calculator formula builder **적용 셀** **표에서 고르기** assigns the spreadsheet's currently selected cell immediately (no pick mode); opening **수식 만들기** also uses the active/selected cell as the default target (`CalculatorDialog`, `FormulaBuilderDialog`).

## [0.7.28] - 2026-06-29

### Added

- Calculator cell color palette: **배경색 ▾** / **글자색 ▾** swatch menus on the toolbar (custom color + clear per channel); context menu **배경색 설정…**, **글자색 설정…**, **색상 초기화**; colors persist in sheet JSON v3 `colors` array and move with cell drag (`SpreadsheetModel`, `SpreadsheetCellColors.h`, `CalculatorDialog`).

## [0.7.27] - 2026-06-29

### Changed

- Calculator formula builder: per-gap **+ − × ÷** operator buttons between value rows (replacing a single global operator); each value row has a **( )** toggle to wrap that term in parentheses; formula preview rebuilds from rows + segments (`FormulaBuilderDialog`).

## [0.7.26] - 2026-06-29

### Changed

- Calculator formula builder **수식 미리보기** field is directly editable; live result preview updates while typing; value rows refresh the preview only when the preview field is not focused (`FormulaBuilderDialog`).

## [0.7.25] - 2026-06-29

### Changed

- Calculator formula builder: dynamic **값** rows with **값 추가** / **삭제** (minimum one row); selected operator joins all non-empty terms (e.g. `A1+B1+C1`); each row has its own **표에서 고르기** (`FormulaBuilderDialog`).

## [0.7.24] - 2026-06-29

### Added

- Calculator **drag-move cells**: drag a selected range to a new location (move, not copy); cell content and borders move together; sheet formulas update references that pointed at moved cells (`FormulaEvaluator::shiftFormulaReferencesInRegion`, `SpreadsheetModel::moveCellRange`, `CalculatorDialog`).

## [0.7.23] - 2026-06-29

### Fixed

- Calculator auto-refresh no longer clears the grid selection: economy snapshot and display-only recalculations use `refreshCellStates()` + `dataChanged` instead of `beginResetModel` / `endResetModel` (`SpreadsheetModel`).

## [0.7.22] - 2026-06-29

### Added

- Calculator **cell borders** (Excel-style): select cells then **테두리 적용 ▾** for all/outside/inside/top/bottom/left/right/none; per-edge border mask on cells, drawn in `SpreadsheetCellDelegate`; persisted in sheet JSON v2 `borders` array (`SpreadsheetBorders`, `SpreadsheetModel`, `CalculatorDialog`).

## [0.7.21] - 2026-06-29

### Added

- Calculator Excel-style **formula bar** above the grid: name box shows active cell or range (`A1`, `A1:C3`); **fx** field shows/edits cell content or `=formula`; Enter or focus loss commits to the selected cell (`CalculatorDialog`).

## [0.7.20] - 2026-06-29

### Added

- Calculator spreadsheet **text cells**: non-numeric input (without a leading `=`) is stored and displayed as plain text; persisted as JSON `kind: "text"`; text cells are not numeric in formulas (`SpreadsheetModel`).

## [0.7.19] - 2026-06-29

### Changed

- Calculator spreadsheet supports multi-cell selection (drag, Ctrl+click, Shift+click); Delete/Backspace and context-menu **선택 셀 지우기** clear all selected cells; formula-pick mode no longer resets to single selection (`CalculatorDialog`).

## [0.7.18] - 2026-06-29

### Changed

- Calculator number display: values with no fractional part show as integers (e.g. `0`, `5`) instead of fixed trailing zeros (`0.0000`); fractional values still respect **소수 자릿수** up to the configured maximum (`SpreadsheetModel::formatNumber`).

## [0.7.17] - 2026-06-29

### Added

- Calculator formula builder **배열 수식 (범위)**: apply one formula pattern to a drag-selected rectangle with relative A1 reference shifting (Excel-style fill); **적용 방식** combo (**한 셀** / **배열 수식**), **적용 범위** pick, confirm dialog, and manual section (`FormulaBuilderDialog`, `FormulaEvaluator::shiftFormulaReferences`, `CalculatorDialog`).

## [0.7.16] - 2026-06-29

### Added

- Calculator spreadsheet: **Delete** / **Backspace** clears selected cell(s) when not editing (`CalculatorDialog`).

## [0.7.15] - 2026-06-29

### Changed

- Calculator spreadsheet cells use center alignment for all content; API-linked cells center icon + value as one block (`SpreadsheetModel`, `SpreadsheetCellDelegate`).

## [0.7.14] - 2026-06-29

### Added

- Calculator **자동 새로고침**: optional interval in minutes (1–120, default 5) with checkbox; `QTimer` calls `refreshExchangeRates` while the dialog is open; persisted in `QSettings` (`CalculatorDialog`).

## [0.7.13] - 2026-06-29

### Added

- Calculator **소수 자릿수** option (0–8, default 4): `DragAdjustSpinBox` in `CalculatorDialog`, persisted in `QSettings` `calculator/decimalPlaces`; applies to number, API-linked, and formula cell display (`SpreadsheetModel::formatNumber`).

## [0.7.12] - 2026-06-29

### Added

- Calculator **수식 만들기**: modeless `FormulaBuilderDialog` with collapsible arithmetic manual, `+ − × ÷` operators, operand fields, live result preview, **표에서 고르기** grid pick (click or drag multi-cell; Esc cancel), toolbar/context-menu entry (`CalculatorDialog`, `FormulaBuilderDialog`).

## [0.7.11] - 2026-06-29

### Fixed

- Calculator API-linked cells no longer paint overlapping text: delegate skips default label draw and right-aligns icon + value (`SpreadsheetCellDelegate`); numeric/formula cells use right alignment (`SpreadsheetModel`).

### Changed

- Default base currency is **Exalted Orb** (`currency:exalted`) instead of Divine Orb (`SpreadsheetModel`, `CalculatorDialog`).

### Added

- Base currency combo: shared favorites (★ button, right-click add/remove, favorites listed first) via `EconomyFavoritesStore` (`CalculatorDialog`).

## [0.7.10] - 2026-06-29

### Added

- Calculator **시세 연동** picker: **즐겨찾기** category, right-click **즐겨찾기 추가/제거**, starred labels, and `QSettings` persistence (`EconomyFavoritesStore`, `CurrencyPickerDialog`).

## [0.7.9] - 2026-06-29

### Added

- Calculator spreadsheet: right-click cell context menu with **시세 연동** and **셀 지우기** (`CalculatorDialog`).

## [0.7.8] - 2026-06-29

### Added

- Calculator **시세 연동** picker: **카테고리** combo filters the item list (전체 + 14 poe.ninja categories); search still works within the selected category (`CurrencyPickerDialog`).

## [0.7.7] - 2026-06-29

### Added

- PoE2 economy Korean names for all 14 poe.ninja calculator categories (~638 items): `EconomyNameKo` + generated `EconomyNameKoData.inc` from PoE2DB (`scripts/fetch-poe2db-ko-names.py`, `PoeNinjaClient::localizeEconomyRates`).

### Changed

- Calculator **시세 연동** picker and rate cells show PoE2DB Korean item names for fragments, runes, essences, uncut gems, expedition items, and other non-currency categories (not only 화폐).

## [0.7.6] - 2026-06-29

### Added

- Calculator fetches all 14 poe.ninja PoE2 currency-exchange categories (화폐, 파편, 심연의 뼈, 미가공 젬, 혈통 보조 젬, 에센스, 영혼 핵, 우상, 룬, 징조, 탐험, 액체 감정, 균열 촉매, 베리시움) in parallel; **시세 연동** picker groups items by category (`PoeNinjaEconomyCategories`, `PoeNinjaClient`, `CurrencyPickerDialog`).

### Changed

- Economy item ids use `category:item` composite keys (legacy `divine` loads as `currency:divine`); base-currency combo still lists 화폐 category only (`SpreadsheetModel`, `CalculatorDialog`).

## [0.7.5] - 2026-06-29

### Fixed

- Calculator currency icons failed to load: PoE2 exchange API image paths are on `web.poecdn.com`, not `poe.ninja` (`poeNinjaAssetUrl`); `CurrencyIconCache::setRates` re-fetches when the resolved URL changes.

## [0.7.4] - 2026-06-29

### Changed

- Calculator last-refresh label uses Korea Standard Time (`Asia/Seoul`) instead of UTC (`CalculatorDialog`).
- Calculator **기준 화폐** combo: any indexed currency can be the rate base (converted from poe.ninja Divine-relative `primaryValue`); choice persists in `QSettings` (`SpreadsheetModel`, `CalculatorDialog`).
- Currency icons always accompany currency UI: placeholder icon while loading in spreadsheet ApiRef cells, **화폐 연동** picker, and base-currency combo (`CurrencyIconCache`, `SpreadsheetCellDelegate`, `CurrencyPickerDialog`).

## [0.7.3] - 2026-06-29

### Changed

- Calculator currency display names use official Korean translations from PoE2DB (`poe2db.tw/kr/Currency`): `CurrencyNameKo` maps all 49 poe.ninja currency ids to localized names; applied on API parse and when refreshing bound spreadsheet cells (`PoeNinjaClient`, `SpreadsheetModel`).

## [0.7.2] - 2026-06-29

### Added

- Calculator currency icons from poe.ninja `items[].image` URLs: disk-cached `CurrencyIconCache`, icon column in spreadsheet cells and **화폐 연동** picker (`CurrencyIconCache`, `SpreadsheetCellDelegate`, `CurrencyPickerDialog`, `PoeNinjaClient`).

## [0.7.1] - 2026-06-29

### Fixed

- Calculator poe.ninja fetch failed on refresh: PoE2 exchange API uses string currency ids (e.g. `alch`), not integers — `PoeNinjaClient::parseExchangeOverview` now parses string ids; league combo omits leagues without a snapshot version (`PoeNinjaClient`, `CalculatorDialog`).

## [0.7.0] - 2026-06-29

### Added

- **시세 계산기:** bottom **계산기** button opens modeless `CalculatorDialog` with spreadsheet grid (`SpreadsheetModel`, `FormulaEvaluator`); poe.ninja PoE2 Currency Exchange via `PoeNinjaClient` (`index-state` + `exchange/.../overview`); league picker, refresh, **화폐 연동** cells, `=A1+B1` formulas; persists sheet in `QSettings` (`CalculatorDialog`, `MainWindow`).

## [0.6.3] - 2026-06-29

### Fixed

- ImageFind block editor: **매칭 실패 시 이전 블록 복귀** and **다음 동작 후 재시도** checkboxes can be enabled together; removed mutual-exclusion UI (`ImageFindEditor`).
- Combined failure handling: first failure runs next block then retries when retry is enabled; on second failure prefers **return to previous** ImageFind when that option is set, otherwise advances to the next ImageFind (`WorkflowRunner`).

## [0.6.2] - 2026-06-29

### Fixed

- Restored first-launch import from prior app installs **SuckbongMachine** and **poez**: auto-save `project.json`, `templates/`, and `QSettings` (window layout, hotkeys, program options) into **PIPBONG** when the new data folder is empty or still contains only the default **예시 기능** stub (`Application`).

## [0.6.1] - 2026-06-29

### Removed

- Legacy **Loop** / **Comment** / **If** block types and editors (`LoopBlock`, `CommentBlock`, `LoopEditor`, `CommentEditor`, `BranchWorkflowEditor`); unknown JSON block types are skipped on load (`BlockFactory`, `BlockEditorDialog`, `CMakeLists.txt`).
- App data migration from pre-PIPBONG folders (`Application::migrateLegacyAppData`).
- Unused `ProgramSettings::showWorkflowRunFeedback`; `FeatureRunMode::Toggle`; `UserInputInterruptMode::None`; QSettings/template JSON legacy hotkey migration (`TemplateCaptureHotkeySettings`, `ImageFindBlock`, `KeyPressBlock`).
- Orphan `SbmVersion.h.in`; unused CMake **debug** build preset.

### Changed

- JSON load accepts only `ImageFind`, `Click`, `KeyPress`, `Wait` blocks; ImageFind saves `templates` array only (no mirror `template` field).

## [0.6.0] - 2026-06-29

### Changed

- Application rebrand **SuckbongMachine** → **PIPBONG**: executable `PIPBONG.exe`, updater `PIPBONGUpdater.exe`, Qt org/app name, window title, project file filter, Win32 overlay/hotkey class names, `PipbongVersion.h`, CMake target `PIPBONG`, vcpkg manifest `pipbong`, IDE launch **Run PIPBONG (Release)** (`CMakeLists.txt`, `Application`, `MainWindow`, `UpdateChecker`, overlays, scripts, `.vscode/`, rules, `AGENTS.md`).
- GitHub: public source **`Baegovda/PIPBONG`**, public releases **`Baegovda/PIPBONG-releases`** (`create-github-release.ps1`, git remote).
- Auto-save migrates from legacy `%LOCALAPPDATA%/SuckbongMachine/SuckbongMachine/` when the PIPBONG data folder is empty (`Application::migrateLegacyAppData`).

## [0.5.99] - 2026-06-29

### Added

- ImageFind block **바로 다음 동작 후 다시 감지 시도, 감지되지 않으면 다음 템플릿 매칭 블록 절차로 넘어감** (`retryAfterNextActionOnFailure` JSON): on first detection failure (miss limit), run the next block once then retry this ImageFind; on second failure jump to the next ImageFind block (`ImageFindBlock`, `ImageFindEditor`, `WorkflowRunner`, `ExecutionContext` defer-retry state).

## [0.5.98] - 2026-06-29

### Added

- ImageFind block **매칭 실패 시 바로 이전 템플릿 매칭 블록으로 돌아감** (`returnToPreviousImageFindOnFailure` JSON): on detection failure (miss limit), `WorkflowRunner` jumps to the previous ImageFind block (`ImageFindBlock`, `ImageFindEditor`, `WorkflowRunner`).

## [0.5.97] - 2026-06-29

### Added

- Feature **기능 편집** option **첫 시작 시 첫 번째 템플릿의 ROI 수정한 뒤 바로 시작** (`editFirstTemplateRoiOnStart` JSON): before run, editable `RoiPreviewOverlay` on the first ImageFind block with templates and custom ROIs; confirm saves ROI and starts workflow; Esc cancels (`Feature`, `FeatureEditDialog`, `JsonSerializer`, `MainWindow`).

## [0.5.96] - 2026-06-29

### Added

- Mandatory IDE build workflow policy: AGENTS.md §3.1 and §8.8, always-applied `.cursor/rules/ide-build-workflow.mdc` (Ctrl+Shift+B / F5 via `build-release.ps1`, tracked `.vscode/`, `cmake.enabled: false`, recovery checklist).

## [0.5.95] - 2026-06-29

### Fixed

- Restore IDE build workflow: `.vscode/tasks.json` default **Build Release** runs `scripts/build-release.ps1`; F5 uses `launch.json` + incremental Release build; `cmake.enabled: false` stops CMake Tools configure/vcpkg conflicts and “task already running” errors; track `.vscode` config in git; ignore `build-clangd/`.

## [0.5.94] - 2026-06-29

### Changed

- New ImageFind blocks default **탐지 재시도** to the last value saved in `QSettings` (`ui/state/imageFindEditor/lastPollIntervalMs`); updated whenever an ImageFind editor is applied (`ImageFindPollIntervalPrefs`, `WorkflowEditorPanel`, `ImageFindEditor`).

## [0.5.93] - 2026-06-29

### Fixed

- Wait and ImageFind ms spin boxes snap to the 5 ms grid on `editingFinished` / apply only — not on every `valueChanged` keystroke, so typing `10` no longer collapses to `0` mid-edit (`WaitEditor`, `ImageFindEditor`).

## [0.5.92] - 2026-06-29

### Fixed

- Incremental builds no longer recompile every translation unit on a version bump: `PIPBONG_VERSION` and update macros moved from global `target_compile_definitions` to generated `PipbongVersion.h` included only by `Application.cpp` and `UpdateChecker.cpp` (`CMakeLists.txt`, `PipbongVersion.h.in`).

## [0.5.91] - 2026-06-29

### Changed

- Workflow block list header resize: removed custom filler column, viewport clamping, and bespoke save/restore wrappers; use standard Qt `QHeaderView::Interactive` + `Stretch` on **요약** with `UiStateManager::registerHeader` persistence (`BlockListWidget`, `WorkflowEditorPanel`, `MainWindow`).

## [0.5.90] - 2026-06-29

### Changed

- AI build policy: run incremental `cmake --build build --config Release` at task close when C++/headers/`CMakeLists.txt` changed; skip docs/rules-only; static `dist/` still user-request only (`AGENTS.md` §3/§9/§10, `.cursor/rules/static-single-exe-build.mdc`, `changelog-versioning.mdc`, `ai-governance.mdc`).

## [0.5.89] - 2026-06-29

### Changed

- ROI correction search region on loop 2+ expands the first-loop match rectangle by ~10% (centered) instead of using the exact template size (`ImageFindBlock::maybeRecordRoiCorrection`).

## [0.5.88] - 2026-06-29

### Fixed

- Workflow block list header stays pinned to the viewport right edge: data-column widths clamp to the visible width, trailing `Stretch` filler absorbs slack, horizontal scroll is disabled, and layout re-syncs on resize/restore (`BlockListWidget`).

## [0.5.87] - 2026-06-29

### Added

- Workflow panel title shows session average loop time beside the last loop duration (`루프 N: X ms · 평균 Y ms`); cumulative average resets when a new run session starts (`FeatureRunSession`, `WorkflowEditorPanel`, `MainWindow`).

## [0.5.86] - 2026-06-29

### Changed

- **직전 매칭** mouse clicks use `clickAtMatchScreen`: optional `SetCursorPos` when not already near the match point, no 16 ms settle or 12 ms tap hold, batched DOWN+UP at cursor; removed 15 ms pre-click delay (`InputSimulator`, `ClickBlock`).

## [0.5.85] - 2026-06-29

### Fixed

- Workflow block list header resize: all data columns (`#` through **매칭**) use `Interactive` drag resize; trailing empty `Stretch` filler column absorbs panel slack instead of stretching **요약** mid-table (`BlockListWidget`).

## [0.5.84] - 2026-06-29

### Changed

- **현재 위치** mouse tap sends batched DOWN+UP in one `SendInput` with no 12 ms hold; coordinate lookup for click-feedback runs only after the click and only when **실행 위치 표시** is enabled (`InputSimulator`, `ClickBlock`, `ExecutionContext`).

## [0.5.83] - 2026-06-29

### Fixed

- **현재 위치** mouse clicks no longer move/settle the cursor before tapping; skip 16 ms settle when the cursor is already at the target (`InputSimulator::clickAtCursor`, `settleCursorAtScreenPos`, `ClickBlock`) — typical block time drops from ~45 ms to ~12 ms (tap hold only).

## [0.5.82] - 2026-06-29

### Fixed

- Workflow block list header no longer stops short of the panel edge: **요약** column uses `QHeaderView::Stretch` to absorb remaining width while other columns stay drag-resizable (`BlockListWidget`).

## [0.5.81] - 2026-06-29

### Fixed

- Workflow ImageFind **기준/감지** column shows the live peak match score on every miss retry and on final block failure, even when below threshold (`WorkflowRunner`, `WorkflowEngine`, `MainWindow`, `WorkflowEditorPanel` run-feedback cache).

## [0.5.80] - 2026-06-29

### Added

- Workflow block list: all columns use `QHeaderView::Interactive` — drag header dividers to resize; layout saved under `workflowBlockList/columns` (`BlockListWidget`, `WorkflowEditorPanel`, `MainWindow`).

## [0.5.79] - 2026-06-29

### Removed

- Workflow block list column resize/persistence: removed `Interactive` modes, hidden stretch filler column, `saveState`/`restoreState`, legacy layout migration, and `ui/state/blockList/header` settings hooks (`BlockListWidget`, `WorkflowEditorPanel`, `MainWindow`).

### Changed

- Workflow block list columns use a fixed layout: metric columns `Fixed` width, **요약** `Stretch` fills remaining space; no user column drag-resize (`BlockListWidget`).

## [0.5.78] - 2026-06-29

### Fixed

- Workflow block list **ROI 보정** column: checkbox indicator is center-aligned via `CenterCheckBoxDelegate` (`BlockListWidget`).

## [0.5.77] - 2026-06-29

### Changed

- Workflow block list **ROI 보정** column moved to the right edge (between **기준/감지** and **매칭**); **ROI 보정** and **매칭** use `Fixed` width with trailing stretch filler so both stay pinned at the viewport right like left columns (`BlockListWidget`).

## [0.5.76] - 2026-06-29

### Added

- Per-block ROI correction when feature **전체 ROI 보정** is off: **ROI 보정** checkbox in ImageFind block editor and checkable **ROI 보정** workflow column (`ImageFindBlock`, `ImageFindEditor`, `BlockListWidget`, `WorkflowEditorPanel`).

### Changed

- Feature **전체 ROI 보정** applies ROI correction to all ImageFind blocks; per-block `roiCorrection` JSON and UI are used only when the feature flag is off (`Feature`, `ExecutionContext`, `MainWindow`, `FeatureEditDialog`).

## [0.5.75] - 2026-06-29

### Changed

- ImageFind **탐색 ROI** toolbar: **미리보기** (blue), **추가** (green), **삭제** (red) buttons use colored styles for clearer affordance (`ImageFindEditor`).
- ROI preview overlay: **확인** / **추가** / **삭제** toolbar segments use distinct green/blue/red fills with bolder labels; ROI borders, fill tint, and resize handles are brighter; ROI index badge moved to the **top-left** corner (`RoiPreviewOverlay`).

## [0.5.74] - 2026-06-29

### Fixed

- Workflow block list column resize: **요약** through **매칭** use the same `Interactive` mode as **#** / **미리보기** / **동작** (removed **요약** `Stretch` and **매칭** `Fixed`); hidden trailing stretch filler absorbs extra viewport width so **매칭** stays at the right edge (`BlockListWidget`).

## [0.5.73] - 2026-06-29

### Changed

- Workflow ImageFind run ROI hint: padded outward border (10 px) stays visible for the whole block (not a 0.48 s flash); border sits outside the real capture haystack so polls no longer hide the overlay; sky-tint outline (`WorkflowRoiFlashOverlay`, `ImageFindBlock`).

## [0.5.72] - 2026-06-29

### Fixed

- Workflow block list **매칭** column pinned to the viewport right edge (`QHeaderView::Fixed`, no trailing filler); extra width goes to **요약** (`Stretch`); metric columns stay independently resizable (`BlockListWidget`).

## [0.5.71] - 2026-06-29

### Fixed

- Workflow block list column resize: trailing hidden stretch filler column absorbs extra viewport width so **요약** no longer shrinks when resizing **동작 시간**–**매칭**; each data column (including **요약**) resizes only via its own divider; legacy 9-column saved layouts still restore (`BlockListWidget`, `WorkflowEditorPanel`).

## [0.5.70] - 2026-06-29

### Added

- Workflow run: when an ImageFind block starts, its search ROI flashes as a faint border on the target window (~480 ms fade); uses the effective search area (including session **ROI 보정**); hidden before capture polls (`WorkflowRoiFlashOverlay`, `ImageFindBlock`, `MainWindow` dismiss on run end).

## [0.5.69] - 2026-06-29

### Added

- Feature **ROI 보정** option in **기능 편집** (shown for **무한 반복** or **N회 반복** ≥2): loop 1 uses user-configured ImageFind search areas; on match, records the matched template bounds as a session-only custom ROI for that block; loop 2+ searches only that rect; JSON `roiCorrection` (default off, omitted when false); corrected coordinates are never saved to blocks (`Feature`, `FeatureEditDialog`, `JsonSerializer`, `ExecutionContext`, `ImageFindBlock`, `WorkflowRunner`, `MainWindow`).

## [0.5.68] - 2026-06-29

### Added

- **마우스 클릭 피드백 애니메이션** dedicated settings dialog (**프로그램 설정 → 설정…**): grouped timing / shape / size controls, checkerboard live preview with looped animation, **다시 재생** and **기본값** (`ClickPointerFeedbackSettingsDialog`, `ClickPointerFeedbackPreviewWidget`, `ClickPointerFeedbackRenderer`).

### Changed

- Program settings no longer embeds click-feedback controls inline; shows a one-line summary and opens the dedicated dialog (`ProgramSettingsDialog`).

## [0.5.67] - 2026-06-29

### Fixed

- Workflow block list column resize: removed `Stretch` on the middle **요약** column (Qt resized the wrong neighbor and felt inverted); all columns are `Interactive`, **요약** auto-fills remaining viewport width, persisted header state is validated for 9 columns and remapped to interactive modes on restore (`BlockListWidget`, `WorkflowEditorPanel`, `MainWindow`).

## [0.5.66] - 2026-06-29

### Changed

- Workflow block list **미리보기** column: single click opens the block editor; double-click on other columns still opens edit (`WorkflowEditorPanel`, `BlockListWidget::PreviewColumn`).

## [0.5.65] - 2026-06-29

### Fixed

- ROI preview overlay: `drawRoiNumberBadge` and `drawSizeChip` used `QRect(left, top, width, height)` but passed right/bottom coordinates as width/height, drawing giant chip/badge rectangles over the game window (`RoiPreviewOverlay`).

## [0.5.64] - 2026-06-29

### Changed

- Daily dev build policy: `PIPBONG_SKIP_WINDEPLOY=ON` on `default` preset skips `windeployqt` on every incremental link (~3 s no-op / ~5 s single-file builds); one-shot `deploy-qt` CMake target and `scripts/deploy-qt.ps1` for Qt DLL deployment (`CMakeLists.txt`, `CMakePresets.json`, `scripts/build-release.ps1`, AGENTS.md §3).

## [0.5.63] - 2026-06-29

### Removed

- Dead legacy UI: `TemplateCaptureDialog`, `CaptureCanvas` (replaced by `ScreenRegionOverlay` + `CaptureConfirmDialog`), `ImageFindPreviewDialog`, `RoiPreviewWidget` (replaced by `RoiPreviewOverlay`), and `FeatureRunModeDialog` (merged into `FeatureEditDialog`); dropped `ImageFindBlock::captureRoiPreview` / `ImageFindRoiPreviewData` and unused `OpenCvQtUtil::drawRoiOverlay` / `drawMatchPreview` (`CMakeLists.txt`, `ImageFindBlock`, `OpenCvQtUtil`).

## [0.5.62] - 2026-06-29

### Removed

- **만약 (If)** workflow block and all related code: `IfBlock`, `IfEditor`, `BlockListIfDisplay`, block-list If chrome/goto pick mode, `BlockType::If`, `workflowJumpIndex` goto jumps, and If add/edit UI (`Block.h`, `BlockFactory`, `BlockListWidget`, `BlockEditorDialog`, `WorkflowEditorPanel`, `UiStrings`, `CMakeLists.txt`). Legacy JSON `"type": "If"` is skipped on load (`BlockFactory::fromJson` returns null). Workflow nesting depth API renamed to `ExecutionContext::enterNestingScope` / `leaveNestingScope` (still used by `Loop` blocks and workflow loop regions).

## [0.5.61] - 2026-06-29

### Added

- Main window **대상 창** panel: **창 표시** button below **창 지정** flashes a pulsing sky-blue border on the target window for ~2.4 s (`TargetWindowHighlightOverlay`, `MainWindow`).

## [0.5.60] - 2026-06-29

### Added

- Feature list **Ctrl+C** / **Ctrl+V** copies and pastes the selected feature (workflow, loop regions, settings); paste inserts below selection as **{name} 복사** with a new id and cleared hotkey; context menu **복사** / **붙여넣기** (`Feature::duplicateAsNewInstance`, `Project::insertFeature`, `FeatureListWidget`, `FeatureListPanel`).

### Changed

- `Feature::clone` now copies workflow loop regions via `Workflow::assignFrom`.

## [0.5.59] - 2026-06-29

### Added

- Feature list **Delete** key removes the selected feature (same confirmation flow as the **삭제** button; disabled while workflow edit controls are off) (`FeatureListWidget`, `FeatureListPanel`).

## [0.5.58] - 2026-06-29

### Changed

- ROI preview overlay visual refresh: slate/emerald palette, softer dim scrim, thin accent borders, subtle fills, circular resize handles, glass size/number chips, bottom hint banner, and cleaner segmented toolbar (`RoiPreviewOverlay`).

## [0.5.57] - 2026-06-29

### Added

- ROI preview overlay shows **ROI 1**, **ROI 2**, … badges on each region (matching the editor list order); active ROI green chip, inactive ghost gray (`RoiPreviewOverlay`).

## [0.5.56] - 2026-06-29

### Added

- Program settings **마우스 클릭 피드백 애니메이션** group: display duration, animation speed, shape (dot+rings / ring only / crosshair / square), color, core size, max expansion, ring count, line thickness, and max opacity — persisted in `QSettings` (`PointerFeedbackSettings`, `ProgramSettingsDialog`, `WorkflowMatchFeedbackOverlay`).

## [0.5.55] - 2026-06-29

### Changed

- ROI preview editable overlay toolbar: segmented pill bar with per-action accent (confirm green, add blue, delete red), shadow, hover tint, and Segoe UI labels; anchored to the active ROI top-left above the box edge (`RoiPreviewOverlay`).

## [0.5.54] - 2026-06-29

### Fixed

- Workflow block list **기준/감지** threshold drag targeted the wrong row: hit-test now uses viewport `columnAt` / `rowAtViewportY` instead of `indexAt(mapTo(widget))`, which shifted Y by the header height (`BlockListWidget`).

## [0.5.53] - 2026-06-29

### Added

- Workflow block list **시도 횟수** column shows ImageFind template detection poll count during runs (live on each retry, final on block finish); cached per feature when switching tabs (`ImageFindBlock`, `ExecutionContext`, `WorkflowEngine`, `BlockListWidget`, `WorkflowEditorPanel`, `MainWindow`).

## [0.5.52] - 2026-06-29

### Added

- Workflow block list **기준/감지** column: horizontal drag on ImageFind rows adjusts match threshold (0.01 step; Shift ×10, Ctrl ×100); persists to block JSON with undo (`BlockListWidget`, `WorkflowEditorPanel`).

## [0.5.51] - 2026-06-29

### Changed

- Feature editor pointer-feedback checkbox label shortened to **실행 위치 표시** (`FeatureEditDialog`).

## [0.5.50] - 2026-06-29

### Changed

- Click/match pointer visual feedback moved from program settings to per-feature **실행 시 클릭·매칭 위치 시각 피드백** in **기능 편집**; JSON `pointerVisualFeedback` (default on, omitted when `true`); run session snapshots the flag (`Feature`, `FeatureEditDialog`, `JsonSerializer`, `FeatureRunSession`, `MainWindow`).

### Removed

- Program-wide `program/runPointerVisualFeedback` (`ProgramSettings`, `ProgramSettingsDialog`).

## [0.5.49] - 2026-06-29

### Fixed

- Post-ImageFind **직전 매칭** clicks less often missed: 15 ms settle after match before click; `InputSimulator` retries `SetCursorPos` until cursor reaches target, waits 16 ms after move, holds button down 12 ms before up, and uses 8 ms multi-click gap (`ClickBlock`, `InputSimulator`).

## [0.5.48] - 2026-06-29

### Added

- Program settings **기능 실행 시 마우스 클릭·매칭 위치 시각 피드백** toggles target-window pulse overlay for ImageFind matches and Click block positions (`ProgramSettings`, `ProgramSettingsDialog`, `MainWindow`, `ClickBlock`, `WorkflowMatchFeedbackOverlay`).

### Changed

- Workflow run pointer overlay: Click blocks emit blue pulses; ImageFind keeps green/red match pulses; all gated by one program setting (consolidates existing `WorkflowMatchFeedbackOverlay` behavior).

## [0.5.47] - 2026-06-29

### Changed

- Editable **ROI 미리보기** overlay: larger resize hit zones (18 px inside, 6 px outside edge); hover/drag cursors use Win32 `IDC_SIZE*` / `IDC_SIZEALL` per handle direction (`RoiPreviewOverlay`).

## [0.5.46] - 2026-06-29

### Added

- ImageFind editable **ROI 미리보기** overlay: **확인** / **추가** / **삭제** toolbar attached above the active ROI box; same actions as block editor OK and ROI toolbar (`RoiPreviewOverlay`, `ImageFindEditor`).

## [0.5.45] - 2026-06-29

### Changed

- ImageFind **ROI 미리보기** overlay supports drag move and corner/edge resize for custom ROIs when the block editor is open; inactive ROIs are ghosts; list selection stays in sync (`RoiPreviewOverlay`, `ImageFindEditor`).

### Removed

- ImageFind **탐색 ROI** toolbar **수정** button — ROI edits happen directly on the preview overlay (`ImageFindEditor`).

## [0.5.44] - 2026-06-29

### Changed

- **전체 딜레이 추가** dialog default ms restores the last confirmed value from `QSettings` `ui/state/workflowEditor/lastBulkInsertWaitMs` (`WorkflowEditorPanel`).

## [0.5.43] - 2026-06-26

### Changed

- In-app update and `create-github-release.ps1` publish to public **`Baegovda/PIPBONG-releases`** (exe only) so **파일 → 업데이트** works while source stays in private **`Baegovda/PIPBONG`**.

## [0.5.42] - 2026-06-26

### Changed

- GitHub repository rename `sbm` → `PIPBONG`: update URL, in-app update repo id (`Baegovda/PIPBONG`), release script, and git remote.

## [0.5.41] - 2026-06-24

### Added

- In-app update: **파일 → 업데이트** checks GitHub Releases (`Baegovda/PIPBONG`), downloads `PIPBONG.exe`, and replaces the running app via `PIPBONGUpdater.exe` (`UpdateChecker`, `MainWindow`).
- `PIPBONGUpdater` helper executable and `scripts/create-github-release.ps1` for publishing `dist/` assets to GitHub Releases.

## [0.5.40] - 2026-06-24

### Changed

- ImageFind block editor auto-shows **ROI 미리보기** on the target window when the editor opens and a search ROI is configured; overlay dismisses when the editor closes or the page is hidden (`ImageFindEditor`, `BlockEditorDialog`).

## [0.5.39] - 2026-06-24

### Added

- If block **이후 이동**: **목록에서 선택** opens workflow block-list pick mode (click or drag to a block, like loop-region selection); Esc cancels (`IfEditor`, `BlockListWidget`, `WorkflowEditorPanel`, `BlockEditorDialog`).

## [0.5.38] - 2026-06-24

### Changed

- Workflow block list **구간 반복** / **만약** header rows: **편집** / **삭제** buttons sit inline immediately after the chip label instead of the far-right columns (`BlockListWidget`).

## [0.5.37] - 2026-06-24

### Changed

- Workflow block list **구간 반복** and **만약** header rows show inline **편집** / **삭제** buttons (right columns); double-click still opens edit (`BlockListWidget`, `WorkflowEditorPanel`).

## [0.5.36] - 2026-06-24

### Added

- If block **이후 이동**: optional jump to a `#` column block in the parent workflow after a successful `then` or `else` branch (`thenGotoBlock` / `elseGotoBlock` JSON, `IfEditor`, `WorkflowRunner`).

## [0.5.35] - 2026-06-24

### Changed

- ImageFind workflow matching: one grayscale conversion per capture poll shared across all templates; skip full `findAllTemplates` enumeration when no prior match regions were consumed (peak match is sufficient); `captureSearchAreaForImageFind` reuses cached target `HWND` without `GetWindowTextW` each poll (`ImageFindBlock`, `ScreenCapture`).
- `isMostlyBlack` uses sparse pixel sampling instead of full-frame `cvtColor` + mean (`ScreenCapture`).

## [0.5.34] - 2026-06-24

### Changed

- Mouse click input uses `SetCursorPos` + batched button `SendInput` again (instant cursor teleport, accurate coords); **직전 매칭** clicks skip `targetWindow()` lookup (`InputSimulator`, `ClickBlock`).

## [0.5.33] - 2026-06-24

### Changed

- Screen capture speed: DXGI Desktop Duplication keeps a cached desktop frame, uses 5 ms `AcquireNextFrame` timeout (was 100 ms), reuses cache on `WAIT_TIMEOUT` for static-screen polls; GDI fallback uses `CreateDIBSection` direct buffer (`DxgiScreenCapture`, `ScreenCapture`).

## [0.5.32] - 2026-06-24

### Fixed

- Workflow editor run feedback (동작 시간, 매칭 시간, match score/thumbnail, loop title timing) persists when switching to another feature and back; per-feature cache in `WorkflowEditorPanel` instead of clearing on `setFeature`.

## [0.5.31] - 2026-06-24

### Fixed

- Workflow mouse click **동작 시간** inflated by per-click `GetWindowTextW` on the target window: `findTargetWindow` now trusts cached `HWND` until `IsWindow` fails; title changes still clear cache via `setTargetWindowTitle` (`ScreenCapture`).
- **직전 매칭** clicks reuse cached physical screen coords from template match instead of `ClientToScreen` every block (`ExecutionContext::lastMatchScreenPoint`, `ImageFindBlock`, `ClickBlock`).

### Changed

- Screen-coordinate clicks batch absolute move + button in one `SendInput` with `MOUSEEVENTF_VIRTUALDESK` (`InputSimulator`).

## [0.5.30] - 2026-06-24

### Fixed

- Workflow mouse clicks no longer jump the cursor toward the bottom-right: restored `SetCursorPos` for screen moves instead of `MOUSEEVENTF_ABSOLUTE` without `MOUSEEVENTF_VIRTUALDESK`, which mis-mapped virtual-screen coordinates (`InputSimulator`).

## [0.5.29] - 2026-06-24

### Changed

- Mouse/keyboard input latency: batched `SendInput` absolute move + button/key tap in one syscall; removed legacy 30 ms key-tap and 50 ms multi-click sleeps on `mouseButton` / `sendXButton`; wheel repeat gap 50 ms → 10 ms; workflow worker raises timer resolution with `timeBeginPeriod(1)` during runs (`InputSimulator`, `WorkflowEngine`).

## [0.5.28] - 2026-06-24

### Fixed

- Workflow **만약** block delete (Delete key): selecting the If header, branch headers, or main row now removes the If block; selecting only a branch inline row removes that branch block (`WorkflowEditorPanel::selectedBlockRows`, `removeSelectedBlocks`).

## [0.5.27] - 2026-06-24

### Changed

- Workflow **만약** blocks use loop-region-style list chrome: condition header row, green **맞으면** / amber **아니면** branch sections with inline branch block rows, tinted overlays, and double-click to edit the If block or a branch block (`BlockListWidget`, `WorkflowEditorPanel`, `ifConditionDisplayLabel`).

## [0.5.26] - 2026-06-24

### Changed

- Workflow loop region fill uses a lighter overlay tint (no duplicate row cell tint); drag-select preview and header chip tint reduced for better block-list text readability (`BlockListWidget`).

## [0.5.25] - 2026-06-24

### Changed

- Feature list run control moved from toolbar to a per-row ▶/■ button on the left of each feature; click runs or stops that feature; Hold mode rows show a disabled play button; context menu **실행** / **중지** uses the clicked row (`FeatureListPanel`, `MainWindow::onFeatureRunRequested`).

## [0.5.24] - 2026-06-24

### Added

- Feature list toolbar **실행** button runs or stops the selected feature (same as hotkey toggle); context menu adds **실행** / **중지** (`FeatureListPanel`, `MainWindow::onRunWorkflow`).

## [0.5.23] - 2026-06-24

### Changed

- Mouse **뒤로 가기** / **앞으로 가기** icons: both thumb paddles on the left side of the mouse; upper paddle = back with ← badge, lower = forward with → badge (`HotkeyBindingIcon::drawMouseSideNavigationIcon`).

## [0.5.22] - 2026-06-24

### Changed

- Workflow loop region header row: custom `LoopRegionHeaderRowDelegate` paints accent bar, ↻ badge chip, bold title, and muted exit-condition text; selection uses stronger highlight tint (`BlockListWidget`).

## [0.5.21] - 2026-06-24

### Fixed

- Workflow block list empty after loop-region header rows: `refresh()` now builds table rows via `setLoopRegions` before `setBlockInfo` and no longer rebuilds the table after populating cells (`WorkflowEditorPanel`).

## [0.5.20] - 2026-06-24

### Changed

- Workflow loop region label: dedicated header row inserted above each region’s start block (between rows) instead of an overlay chip on the first block row (`BlockListWidget` table-row mapping, `WorkflowEditorPanel` selection/double-click).
- Loop region delete from header double-click menu no longer shows a confirmation dialog (`WorkflowEditorPanel::onLoopRegionLabelDoubleClicked`).

## [0.5.19] - 2026-06-24

### Added

- One-click Release build: repo-root `빌드.bat` and Cursor default task **Ctrl+Shift+B** via `scripts/build-release.ps1` (auto-configure if `build/` missing, kill running exe before link).

## [0.5.18] - 2026-06-24

### Fixed

- Grayscale templates no longer match saturated color UI: auto-detect low-chroma templates and reject haystack hits whose match region exceeds a channel-spread threshold (`ImageMatcher`, `ImageFindBlock` workflow + match test).

## [0.5.17] - 2026-06-24

### Added

- Workflow loop regions show grouped chrome on the block list: left accent bar, top/bottom bracket lines, row tint, and **구간 반복 · {condition}** label chip; double-click label opens edit/delete menu (`BlockListWidget`, `WorkflowEditorPanel`).

## [0.5.16] - 2026-06-24

### Changed

- Wait block UI terminology **지연** → **딜레이**: block type label, editor title, bulk **전체 딜레이 추가/삭제**, and run log messages (`UiStrings`, `WaitEditor`, `WorkflowEditorPanel`, `WaitBlock`).

## [0.5.15] - 2026-06-24

### Changed

- Workflow **구간 반복**: click **구간 반복** to enter drag-pick mode on the block list (highlight preview, `↻` on range start); release opens exit-condition dialog with locked range; Esc or button toggles off; right-click button opens **구간 반복 목록** for edit/delete (`BlockListWidget`, `WorkflowEditorPanel`, `WorkflowLoopRegionEditDialog`).

## [0.5.14] - 2026-06-24

### Changed

- Mouse click input path optimized: `SetCursorPos` plus button-only `SendInput` (replaces 3-event absolute move batch); skip modifier `GetAsyncKeyState` snapshot when the block has no Ctrl/Alt/Shift; multi-click gap 10 ms → 1 ms (`InputSimulator::clickAt`, `clickAtClient`).

## [0.5.13] - 2026-06-24

### Changed

- AI build policy: **do not** run `cmake --build` at task close by default; build **only when the user explicitly requests** (`AGENTS.md` §3/§9/§10, `.cursor/rules/static-single-exe-build.mdc`, `changelog-versioning.mdc`, `ai-governance.mdc`).

## [0.5.12] - 2026-06-24

### Changed

- **항상 위** checkbox moved to custom title bar beside minimize; **설정** button added left of bottom **종료** (opens program settings); title bar **설정** menu removed (`CustomTitleBar`, `MainWindow`).

## [0.5.11] - 2026-06-24

### Changed

- Main window bottom area: **로그** and **대상 창** panels side by side in a horizontal splitter (resizable; state persisted as `main/bottomHorizontal`) (`MainWindow`).

## [0.5.10] - 2026-06-24

### Changed

- Wait block delay fields use 5 ms steps (`ms`, `minMs`, `maxMs`); legacy JSON values snap on load; editor drag/wheel/typing and **전체 지연 추가** dialog use `snapWaitDelayMs` (`WaitBlock`, `WaitEditor`, `WorkflowEditorPanel`).

## [0.5.9] - 2026-06-24

### Changed

- ImageFind **탐색 ROI** toolbar buttons renamed **미리보기** / **추가** / **수정** / **삭제** (removed **ROI** prefix); order is preview → add → edit → delete (`ImageFindEditor`).

## [0.5.8] - 2026-06-24

### Added

- Shared theme-aware secondary text colors and `HintLabel` widget (`UiThemeColors.h`, `HintLabel`); dark-mode hints use readable sky-blue tint instead of `palette(mid)` / `#666`.

### Changed

- ImageFind ROI/template hints, Click editor hints, program settings, loop-region dialog, and block type-change note use `HintLabel`.
- Hotkey binding chip idle/capture styles are theme-aware on dark backgrounds (`FeatureEditDialog`, `HotkeyCaptureDialog`, `ClickEditor`, `ImageFindEditor`).
- Feature list muted column text and target-window detail captions use `secondaryHintTextColor` (`FeatureListPanel`, `TargetWindowDetailPanel`).
- `AnimatedTwoWaySwitch` inactive label uses readable secondary hint color.

## [0.5.7] - 2026-06-24

### Changed

- ImageFind **ROI 미리보기** button keeps label **ROI 미리보기** when overlay is on (checked state only; no **끄기** suffix) (`ImageFindEditor::updateRoiPreviewButton`).

## [0.5.6] - 2026-06-24

### Changed

- ImageFind **탐지 재시도** interval uses 5 ms steps (min 5 ms); legacy JSON values snap on load; drag/wheel/typing snap via `snapImageFindPollIntervalMs` (`ImageFindBlock`, `ImageFindEditor`).
- `DragAdjustSpinBox` drag step now uses `singleStep()` with Shift ×10 and Ctrl ×100 (aligned with `DragAdjustDoubleSpinBox`).

## [0.5.5] - 2026-06-24

### Changed

- Drag-adjust numeric fields require 4 horizontal pixels per step (was 1 px); Shift/Ctrl multipliers unchanged (`DragAdjustSpinMouse.h`).

## [0.5.4] - 2026-06-24

### Changed

- Workflow editor bulk wait buttons renamed **광역 지연 추가** / **광역 지연 삭제** → **전체 지연 추가** / **전체 지연 삭제** (`WorkflowEditorPanel`).

## [0.5.3] - 2026-06-24

### Added

- **프로그램 설정** dialog (**설정** menu): option **기능 실행 시 해당 기능을 자동으로 선택** (default on) persisted in `QSettings` `program/autoSelectRunningFeature` (`ProgramSettings`, `ProgramSettingsDialog`, `MainWindow::selectRunningFeatureForDisplay`).

## [0.5.2] - 2026-06-24

### Added

- Workflow-level **구간 반복**: `#` block range loop regions on the feature workflow (not a separate block) with exit conditions; **구간 반복** dialog in workflow editor; list row `↻` marker and tint; JSON `workflow.loopRegions` with 1-based `startBlock`/`endBlock` (`Workflow`, `WorkflowLoopRegion`, `WorkflowRunner`, `WorkflowLoopRegionsDialog`, `BlockListWidget`, `JsonSerializer`).

### Changed

- Workflow **블록 추가** toolbar no longer includes the legacy **구간 반복** block type (existing `Loop` blocks in saved projects still load and run).

## [0.5.1] - 2026-06-24

### Changed

- AI build policy: prefer incremental `cmake --build build --config Release` at task close only when C++/UI changed; no mid-task builds; no `cmake --preset` on every close; skip build for docs/rules-only or when user requests skip (`AGENTS.md` §3/§9/§10, `.cursor/rules/static-single-exe-build.mdc`, `changelog-versioning.mdc`, `ai-governance.mdc`).

## [0.5.0] - 2026-06-24

### Added

- **구간 반복** workflow block (`Loop`): nested `body` workflow repeats until an exit condition is met, then execution continues to the next block; conditions `DetectionFailed` / `DetectionSucceeded` / `LastMatchSuccess` / `LastMatchFailed`; `detectionMissLimit` for fail-fast ImageFind inside the loop (`LoopBlock`, `LoopEditor`, `BlockFactory`, `WorkflowEditorPanel`, `BranchWorkflowEditor`).
- `ExecutionContext::clearDetectionFailedFlag()` for per-iteration loop exit checks.

## [0.4.29] - 2026-06-24

### Changed

- Feature **사용자 입력 시** default is **완전 정지** (`Stop`); **사용 안 함** removed from the editor combo; legacy JSON `"None"` loads as `Stop` (`Feature`, `FeatureEditDialog`, `UserInputInterruptMode`, `JsonSerializer`).

## [0.4.28] - 2026-06-24

### Added

- Run keyboard restore: PIPBONG tracks synthetic KEYDOWN/KEYUP during workflow runs and releases any still-held keys when each loop iteration or feature session ends; user-held modifiers at session start are never tracked and stay down (`ExecutionContext`, `InputSimulator`, `WorkflowEngine`, `MainWindow::finishRunSession`).

## [0.4.27] - 2026-06-24

### Added

- KeyPress block **수정키만** mode: run Ctrl/Alt/Shift actions without a main key; **지우기** clears key input; JSON `useMainKey: false` (`KeyPressBlock`, `KeyPressEditor`, `InputSimulator::sendKey`).

## [0.4.26] - 2026-06-24

### Added

- KeyPress block modifier keys (Ctrl/Alt/Shift) support per-modifier **사용 안 함** / **탭** / **누름** / **뗌** actions; JSON `ctrlAction` / `altAction` / `shiftAction` (`KeyPressModifierActions`, `KeyPressEditor`, `InputSimulator::sendKey`); legacy `ctrl`/`alt`/`shift` booleans load as `Down`.

## [0.4.25] - 2026-06-24

### Fixed

- Workflow ImageFind match-feedback pulse overlay no longer affects template matching: `hideBeforeCapture()` clears and hides the Win32 overlay synchronously before each poll capture (`WorkflowMatchFeedbackOverlay`, `ImageFindBlock::execute`).

## [0.4.24] - 2026-06-24

### Fixed

- Drag-adjust numeric fields no longer crash on single click: removed synthetic mouse events that re-entered the line-edit `eventFilter` recursively (stack overflow); click now focuses the line edit directly (`DragAdjustSpinBox`, `DragAdjustDoubleSpinBox`).

## [0.4.23] - 2026-06-24

### Changed

- Drag-adjust numeric fields: single click enters text input; horizontal drag works anywhere on the field (including the line-edit area) after `startDragDistance`; shared mouse logic in `DragAdjustSpinMouse.h` (`DragAdjustSpinBox`, `DragAdjustDoubleSpinBox`).

## [0.4.22] - 2026-06-24

### Fixed

- ImageFind **ROI 수정** pick overlay now ghosts all existing ROIs including the one being edited (was excluded, so single-ROI edits showed no guide) (`ImageFindEditor::startRoiPick`).

## [0.4.21] - 2026-06-24

### Added

- `DragAdjustDoubleSpinBox`: decimal drag-adjust input without stepper arrows; Shift ×10 and Ctrl ×100 step multipliers per pixel (`ui/widgets/DragAdjustDoubleSpinBox`).
- Program-wide numeric-input policy: [§8.7](#87-drag-adjust-numeric-input-mandatory-default), `.cursor/rules/drag-adjust-numeric-input.mdc`.

### Changed

- All block-editor and feature-dialog numeric fields now use drag-adjust spin boxes (no up/down arrows): ImageFind **임계값** (`DragAdjustDoubleSpinBox`), Click X/Y, Wait ms, feature repeat/exit counts (`DragAdjustSpinBox` in `ImageFindEditor`, `ClickEditor`, `FeatureEditDialog`, `FeatureRunModeDialog`).

## [0.4.20] - 2026-06-24

### Changed

- Click block editor coordinate pick button label **마우스로 좌표 지정** → **좌표 기록 (3초)** (`ClickEditor`).

### Added

- ImageFind block editor **ROI 수정** button: re-pick selected ROI in the list; other ROIs shown as ghosts during edit (`ImageFindEditor`).

## [0.4.19] - 2026-06-24

### Fixed

- Click coordinate pick cancel (Esc or **마우스로 좌표 지정 취소**): countdown tooltip now hides immediately; block editor no longer parks off-screen during pick (`CursorPositionPicker`, `ClickEditor`).

## [0.4.18] - 2026-06-24

### Changed

- Click block editor: **직전 매칭** + **매칭 중심 기준 상대 좌표** now shows the same **좌표** group as **고정 좌표** (X/Y, mouse pick, cursor hotkey, live cursor, client-coords toggle) (`ClickEditor`).

## [0.4.17] - 2026-06-24

### Changed

- ImageFind block editor layout reorganized: **매칭 설정** group, template list with side preview and toolbar row, compact ROI section with hint (`ImageFindEditor`).

## [0.4.16] - 2026-06-24

### Added

- ImageFind multi-ROI search: `customRegions` JSON array, ROI list in editor (**ROI 추가** / **삭제**), ordered try-all-ROIs execution, multi-rect pick ghost + preview + match-test overlay (`ImageFindBlock`, `ImageFindEditor`, `ScreenRegionOverlay`, `RoiPreviewOverlay`, `MatchTestOverlay`).

## [0.4.15] - 2026-06-24

### Changed

- Feature list toolbar button label **수정** → **편집** (`FeatureListPanel`).

## [0.4.14] - 2026-06-24

### Changed

- Feature edit dialog: **연속 실패 허용** spin row is shown only when **연속 감지 실패 시 종료** is checked (무한 반복 / 누를 동안 modes) (`FeatureEditDialog`).

## [0.4.13] - 2026-06-24

### Added

- Click block editor **좌표 입력 단축키** (default **F1**, rebindable via `QSettings` `hotkeys/clickCursorPosition`): while the mouse block editor is open, presses fill current cursor coordinates into fixed/offset fields (`ClickCursorHotkeySettings`, `ClickEditor`).

## [0.4.12] - 2026-06-24

### Changed

- ImageFind block editor **탐지 재시도** interval: 1 ms minimum and 1 ms step (was 50 ms minimum / 50 ms step); uses `DragAdjustSpinBox` (`ImageFindEditor`); legacy JSON values below 1 ms clamp to 1 on load (`ImageFindBlock`).

## [0.4.11] - 2026-06-24

### Added

- Feature option **사용자 입력 시** (`userInputInterrupt` JSON): **일시정지** toggles workflow pause/resume on physical keyboard or mouse-button input (excluding movement and injected/PIPBONG input); **완전 정지** stops the run (`UserInputInterruptMonitor`, `FeatureEditDialog`, `ExecutionContext`, `MainWindow`).

## [0.4.10] - 2026-06-24

### Added

- Workflow block list **매칭 시간** column beside **동작 시간**: cumulative screen capture + template-match work for ImageFind blocks, excluding poll-interval sleep (`BlockResult::imageFindMatchDurationMs`, `ImageFindBlock`, `BlockListWidget`, `WorkflowEditorPanel`).

## [0.4.9] - 2026-06-24

### Changed

- ImageFind **ROI 영역 지정** pick overlay ghosts the current custom ROI as a faint dotted gray region (`ScreenRegionOverlay::StartPickOptions::existingRoiPhysical`, `ImageFindEditor`).

## [0.4.8] - 2026-06-24

### Added

- Workflow ImageFind run feedback: semi-transparent pulse animation on the target window at each detection attempt (peak match location), green on success and red on miss (`WorkflowMatchFeedbackOverlay`, `ExecutionContext`, `ImageFindBlock`, `MainWindow`).

## [0.4.7] - 2026-06-24

### Changed

- Workflow block list **기준/감지** column shows detected match confidence to 2 decimal places instead of 3 (`BlockListWidget`).

## [0.4.6] - 2026-06-24

### Added

- ImageFind block supports multiple templates per block with `templates` JSON array and `templateMatchMode` (`Any` = 하나라도, `All` = 모두); editor list UI with add/remove, animated mode switch, and combined match test (`ImageFindBlock`, `ImageFindEditor`).

## [0.4.5] - 2026-06-24

### Changed

- ImageFind ROI button renamed **ROI 선택** → **ROI 영역 지정**; toggles to **ROI 영역 지정 취소** while pick overlay is active and a second click dismisses the pick (`ImageFindEditor`).

## [0.4.4] - 2026-06-22

### Changed

- Click block editor: **이동만** moved from action combo to checkbox beside **대상**; hides **동작 설정** group when checked (`ClickEditor`).
- Click block editor action group title **마우스** → **동작 설정**; live cursor label uses theme sky-blue accent via `QPalette` (`ClickEditor`).

## [0.4.3] - 2026-06-22

### Added

- Click block **이동만** action (`MoveOnly`): moves cursor to target without button press; JSON `action: "MoveOnly"`; client path uses `WM_MOUSEMOVE` (`ClickBlock`, `InputSimulator`, `ClickEditor`).

## [0.4.2] - 2026-06-22

### Changed

- Feature edit dialog: **반복 횟수** row hidden for **무한 반복** and **누를 동안**; shown only for **N회 반복** (`FeatureEditDialog`, `FeatureRunModeDialog`).

## [0.4.1] - 2026-06-22

### Added

- Click block editor shows live cursor position (`현재 커서: X …, Y …`) updated every 50 ms; respects **클라이언트 좌표** toggle and target-window lookup (`ClickEditor`).

## [0.4.0] - 2026-06-22

### Added

- **If (만약)** workflow block: nested `then` / `else` branch workflows, conditions `LastMatchSuccess` / `LastMatchFailed` / `DetectionFailed` with optional `negate` (`IfBlock`, `BlockFactory`, JSON `type: "If"`).
- `WorkflowRunner`: shared linear workflow execution loop with optional UI hooks; used by `WorkflowEngine` and `IfBlock` branch execution.
- `IfEditor` + `BranchWorkflowEditor`: condition UI and mini branch block lists in `BlockEditorDialog`; **만약** add button and diamond preview icon in `WorkflowEditorPanel`.

### Changed

- Workflow block list **동작** column shows **분기** for If blocks (`UiStrings::blockTypeWorkflowActionName`).

## [0.3.21] - 2026-06-22

### Changed

- Mouse **뒤로 가기** / **앞으로 가기** icons: browser-style chevron badge on the side-button paddle instead of a plain side tab (`HotkeyBindingIcon::drawMouseSideNavigationIcon`, `WorkflowEditorPanel` click preview).

## [0.3.20] - 2026-06-22

### Added

- `HotkeyBindingIcon`: drawn key-cap and mouse-button icons for feature hotkeys (`ui/HotkeyBindingIcon`).

### Changed

- Feature list **키** column shows hotkey icons instead of text labels; unbound rows still show `—` (`FeatureListPanel`, `FeatureListItemDelegate`).

## [0.3.19] - 2026-06-22

### Added

- `DragAdjustSpinBox`: spin box without stepper arrows; drag horizontally to adjust value (Shift ×10, Ctrl ×100 per pixel) (`ui/widgets/DragAdjustSpinBox`).

### Changed

- Wait block editor delay inputs use `DragAdjustSpinBox` with separate `ms` label beside the field instead of a spin-box suffix (`WaitEditor`).

## [0.3.18] - 2026-06-22

### Changed

- KeyPress block editor: **키보드** key field and **동작** combo on one row; **조합키** (Ctrl/Alt/Shift) on the row below (`KeyPressEditor`).

## [0.3.17] - 2026-06-22

### Added

- Infinite-repeat exit condition: optional **연속 감지 실패 시 종료** in feature editor (`Feature::infiniteExitAfterConsecutiveMisses`, `FeatureEditDialog`); when enabled for **무한 반복** or **누를 동안**, stops after N consecutive loop iterations where template matching fails (`MainWindow`, `ExecutionContext::imageFindMaxMissAttempts`, `ImageFindBlock`); persisted as JSON `infiniteExitAfterConsecutiveMisses`.

## [0.3.16] - 2026-06-22

### Added

- `AnimatedTwoWaySwitch`: pill track with sliding circular thumb and `QPropertyAnimation` between two labeled sides (`ui/widgets/AnimatedTwoWaySwitch`).

### Changed

- Wait block editor: **고정** / **랜덤** mode uses the animated two-way switch; input row below shows `[ms]` for fixed or `[ms]~[ms]` for random (`WaitEditor`).

## [0.3.15] - 2026-06-22

### Changed

- Block type UI labels: **클릭** → **마우스**, **이미지 찾기** → **템플릿 매칭**, **대기** → **지연** in block editor type buttons, editor window titles, workflow add buttons, and bulk-wait tools (`UiStrings`, `ClickEditor`, `ImageFindEditor`, `WaitEditor`, `WorkflowEditorPanel`, `ImageFindBlock::summary`); workflow **동작** column shows **템플릿** for ImageFind blocks.

## [0.3.14] - 2026-06-22

### Fixed

- Click/KeyPress block modifiers no longer stay down into the next workflow step: `releaseAppliedModifiers` compares against a pre-block `ModifierSnapshot` so PIPBONG-applied Ctrl/Alt/Shift are released after Tap while user-held keys are not (`InputSimulator`).

## [0.3.13] - 2026-06-22

### Changed

- KeyPress block editor: label **키** → **키보드**; block picker **키 입력** → **키보드**; Ctrl/Alt/Shift on one row (`KeyPressEditor`, `UiStrings.h`).

## [0.3.12] - 2026-06-22

### Changed

- Build policy: default preset is fast dynamic (`build/Release/`); static single-exe `dist/` build only when the user explicitly requests distribution (`CMakePresets.json`, `.cursor/rules/static-single-exe-build.mdc`, AGENTS.md §3 / §9 / §10).

## [0.3.11] - 2026-06-22

### Changed

- Click block editor: **뒤로 가기** / **앞으로 가기** use dedicated button categories with **동작** 클릭/누름/뗌; side-button X1/X2 down/up/tap batched with cursor move in `InputSimulator::clickAt` (`ClickEditor`, `ClickBlock::summary`).

## [0.3.10] - 2026-06-22

### Changed

- Click block editor: **버튼** `휠` unifies wheel click/scroll; **동작** shows 올림/내림/클릭/누름/뗌 for wheel and 클릭/누름/뗌 for other buttons (홀드/릴리즈 renamed) (`ClickEditor`, `ClickBlock::summary`).

## [0.3.9] - 2026-06-22

### Changed

- Distribution build policy: `default` CMake preset is static single-exe (`x64-windows-static`, `build-static/`); ship `dist/PIPBONG.exe` only. Optional `dynamic-dev` preset for local DLL builds (`CMakePresets.json`, `.cursor/rules/static-single-exe-build.mdc`, AGENTS.md §3 / §9 / §10).

## [0.3.8] - 2026-06-22

### Fixed

- Client-coordinate clicks no longer swallow input: `clickAtClient` converts to screen coords and uses atomic `SendInput` move+click via `clickAt` instead of a separate cursor move plus `SendMessage` (`InputSimulator`).

## [0.3.7] - 2026-06-22

### Fixed

- Client-coordinate clicks (including **직전 매칭**) now move the physical cursor to the target before `SendMessage` button events (`InputSimulator::clickAtClient`).

## [0.3.6] - 2026-06-22

### Added

- Static single-exe build preset: `cmake --preset static` with vcpkg `x64-windows-static`, `PIPBONG_STATIC_BUILD`, `qt_import_plugins`, and post-build copy to `dist/PIPBONG.exe` (`CMakePresets.json`, `CMakeLists.txt`).

## [0.3.5] - 2026-06-22

### Added

- Application icon from `Pipbong.ico`: Windows executable resource (`resources/PIPBONG.rc`), Qt embedded resource (`resources/app.qrc`), `QApplication::setWindowIcon`, and custom title bar badge pixmap (`Application`, `CustomTitleBar`).

## [0.3.4] - 2026-06-22

### Changed

- Feature list rows use a uniform background; removed alternating zebra striping and per-row running accent hues (`paintFeatureListRowChrome`).

## [0.3.3] - 2026-06-22

### Fixed

- Feature list **기능|방식** header divider drag moved opposite to the cursor: `modeColumnWidth` now decreases when dragging right (mode column right edge is anchored at the hotkey boundary) (`FeatureListHeaderWidget::applyDrag`).

## [0.3.2] - 2026-06-22

### Changed

- Feature list panel full visual redesign: grouped **기능 목록** layout with rounded table frame, styled toolbar buttons, custom row/header chrome (zebra rows, selection bar, running hue accent), and transparent list styling (`FeatureListPanel::setupUi`, `applyFeatureListPanelStyle`, `paintFeatureListRowChrome`, `paintFeatureListHeaderChrome`).
- Feature list **기능** / **방식** / **키** header labels and all row cell text center-aligned (`FeatureListHeaderWidget`, `FeatureListItemDelegate`, `drawCellText`, `paintFeatureName`).

## [0.3.1] - 2026-06-22

### Changed

- Feature list column resize simplified: fixed 4 px column gap; only two draggable header dividers (**기능|방식** → mode width, **방식|키** → hotkey width) plus row height; removed separate gap handles and overlapping hit zones (`FeatureListColumnLayout`, `FeatureListHeaderWidget`).

## [0.3.0] - 2026-06-22

### Added

- Feature list drag-and-drop reorder: row drag with blue insertion line; `Project::moveFeature`, `FeatureListWidget`, persisted feature order in project JSON (`FeatureListPanel`).
- Feature list panel column layout: drag header dividers to adjust **기능|방식** and **방식|키** gaps independently, **방식** / **키** column widths, and row height; values persist via `UiStateManager` (`ui/state/featureList/columns/*`, `FeatureListHeaderWidget`, `FeatureListColumnLayout`).
- Click block modifier keys: optional Ctrl/Alt/Shift during mouse actions (`ClickBlock::modifiers`, `ClickEditor`, `InputSimulator`); JSON `ctrl` / `alt` / `shift` on `Click` blocks.
- Concurrent feature runs: per-feature `WorkflowEngine` session (`FeatureRunSession`, `MainWindow::m_runSessions`); multiple features via hotkeys; per-feature repeat/hold loops; log lines prefixed with `[feature name]`.
- Custom frameless title bar (`CustomTitleBar`): **파일** menu, centered project title, SB badge, window controls, drag/double-click maximize, DWM rounded corners, edge resize hit-testing (`MainWindow`, `Qt::FramelessWindowHint`).
- Workflow panel title shows last completed loop timing (`루프 N: X ms (성공|실패)`) via `WorkflowEditorPanel::setLoopTiming`.
- Physical keyboard preservation policy: [§8.6](#86-physical-keyboard-state-during-workflow-runs-mandatory--do-not-regress), `.cursor/rules/physical-keyboard-preservation.mdc`.
- UX regression checklist for overlay/template capture: [§8.5](#85-template-capture-and-post-pick-ux-mandatory--manual-verify), `.cursor/rules/ux-regression-checklist.mdc`.

### Changed

- Versioning policy: **mandatory patch bump at end of every completed user task** — move `[Unreleased]` into a version section and update `CMakeLists.txt` before closing work ([§10](#10-versioning-policy), `.cursor/rules/changelog-versioning.mdc`, `.cursor/rules/ai-governance.mdc`).
- KeyPress block summary uses compact key names (e.g. `Ctrl+Space` tab) instead of raw VK codes (`HotkeyBinding::keyDisplayName`, `KeyPressBlock::summary`).
- Feature list column headers (**기능** / **방식** / **키**): theme-aware accent text, bold font, `AlternateBase` strip, divider line (`FeatureListHeaderWidget`).
- Custom title bar displays the same text as the Windows taskbar: status merged into `setWindowTitle()`; `CustomTitleBar` mirrors `windowTitle()` (`MainWindow::syncWindowTitleDisplay`, `CustomTitleBar::syncFromWindowTitle`).
- Feature list panel width no longer capped at 220 px; horizontal splitter can widen the panel.
- Custom title bar: removed **실행** menu (run/stop via feature hotkeys); **파일** menu layout margins adjusted.
- Feature list compact three-column layout with elided text and compact run-mode glyphs (`FeatureListPanel`, `FeatureListItemDelegate`).
- Workflow block list **동작** column: ImageFind shown as **이미지**; workflow editor tool row consolidated (`WorkflowEditorPanel`).
- Workflow block list run feedback: `QVariantAnimation` glass flash; removed continuous sin-wave glow (`BlockListWidget`).
- Log panel **로그** `QGroupBox` styling matches **대상 창** detail panel (`MainWindow::setupUi`).
- ImageFind match selection: top-leftmost threshold hit; peak used for fast miss detection (`ImageFindBlock::trySelectImageFindMatch`).
- Status messages (**자동 저장됨**, **실행 중**, etc.) in window title (taskbar + custom title bar) instead of bottom status bar (`MainWindow::showTransientStatus`, `setPersistentStatus`).

### Fixed

- Feature list header column resize: independent `nameModeGap` / `modeHotkeyGap`; one handle per property; closest-handle hit testing; dotted guide lines (`FeatureListColumnLayout`, `FeatureListHeaderWidget`).
- Custom title bar project title invisible: `QSizePolicy::Ignored` zero-width label fixed; explicit sync on title change (`CustomTitleBar`, `MainWindow`).
- Click/KeyPress modifier release no longer clears physically held Shift/Ctrl/Alt (`GetAsyncKeyState` guards, `InputSimulator`).
- Hold/click workflows no longer drop physically held Shift on loop end: no `AttachThreadInput`; client `SendMessage` clicks; hotkey swallow in LL hooks; removed `reassertPhysicallyHeldModifiers` (`HotkeyManager`, `InputSimulator`, `MainWindow`).
- Template capture UX: no off-screen editor park for capture path; overlay dismiss on editor close; cursor visibility after pick; BitBlt-only template PNG (`ImageFindEditor`, `ScreenRegionOverlay`, `ScreenCapture`, `BlockEditorDialog`).
- Application startup crash after custom title bar (`0xC00000FD`): no `setStyleSheet` from `changeEvent` (`CustomTitleBar`).

## [0.2.0] - 2026-06-22

### Added

- Main window bottom bar: **항상 위** checkbox left of **종료** toggles `Qt::WindowStaysOnTopHint`; preference persisted in `QSettings` (`ui/state/mainWindow/alwaysOnTop`, `MainWindow::applyAlwaysOnTop`).

### Changed

- Target window UI: removed title text field and **창 찾기** button; **창 지정** only, aligned to the right of the detail panel on one row (`MainWindow::setupUi`); target title stored via pick + project JSON only.
- Run launch warmup: `RunWarmup::prefetch` runs after app startup and **창 지정** (`MainWindow::scheduleRunWarmup`).
- Click block **직전 매칭** target: optional **매칭 중심 기준 상대 좌표** offset from the last match center (`lastMatchRelativeOffset`, `ClickEditor`, `ClickBlock::execute`).
- ImageFind block editor: optional **템플릿 캡처 단축키 (전역)** starts **화면에서 캡처** via a low-level keyboard hook only while the ImageFind editor page is visible in `BlockEditorDialog` (`TemplateCaptureHotkeySettings`, `ImageFindEditor`).
- Workflow block list **동작 시간** column (left of **기준/감지**): records each block's elapsed ms from start until completion before advancing to the next block (`WorkflowEngine::blockFinished`, `BlockListWidget`, `WorkflowEditorPanel`); cleared at each new run start.
- Workflow run log: each completed loop prints **루프 N: X ms (성공|실패)** on every iteration including repeat/hold sessions (`MainWindow::logLoopCompletion`, `QElapsedTimer` from `onEngineStarted` to `onEngineFinished`).
- Main window target-window detail line: HWND, title, class, DWM bounds, client size, process name, and visibility state after **창 지정** (`ScreenCapture::queryTargetWindowInfo`, `MainWindow::updateTargetWindowDetails`).
- Workflow block list clipboard: **Ctrl+C** / **Ctrl+V** copy and paste one or more selected blocks; paste inserts below the bottommost selected row (append when nothing selected); **Delete** removes selected blocks; extended row selection in `BlockListWidget`.
- Workflow undo/redo: **Ctrl+Z** / **Ctrl+Y** (or **Ctrl+Shift+Z**) per-feature workflow history in `WorkflowEditorPanel` (`Workflow::assignFrom`, up to 100 snapshots); history clears when switching features.
- Click block button types: **오른쪽**, **휠 클릭**, **휠 올림**, **휠 내림**, **뒤로 가기**, **앞으로 가기** (`MouseButton`, `InputSimulator`, `ClickEditor`); JSON `button`: `Back`, `Forward`, `WheelUp`, `WheelDown`; workflow **미리보기** icons for each button type (`WorkflowEditorPanel`).
- KeyPress block workflow **미리보기** icons: key-cap badge with compact key label (letters, digits, F-keys, arrows, specials) and modifier prefix (`C`/`A`/`S`) in `WorkflowEditorPanel`.
- Wait block workflow **미리보기** icon: drawn analog clock in `WorkflowEditorPanel::waitBlockPreviewIcon`.
- ImageFind **매칭 테스트** shows results on the target window via Win32 semi-transparent `MatchTestOverlay` (green hit boxes with confidence labels, click-through, Esc to close); `ImageFindBlock::testMatch` returns all threshold hits via `findAllTemplates`.
- ImageFind **매칭 테스트** toggle: second **매칭 테스트** click or **매칭 테스트 끄기** dismisses overlay without re-running; Esc uses low-level keyboard hook (`MatchTestOverlay`) when `RegisterHotKey` cannot receive focus.
- Workflow editor **광역 대기 삭제** button (was **대기 전부 삭제**) removes all Wait blocks from the current feature in one action with undo support (`WorkflowEditorPanel::onRemoveAllWaitBlocks`).
- Workflow editor **광역 대기 추가** button (was **사이에 대기 추가**) prompts for wait duration in ms and inserts that fixed delay between every adjacent pair of blocks (`WorkflowEditorPanel::onInsertWaitBetweenBlocks`, `QInputDialog`).

### Fixed

- Application startup crash (~4 s, exit `0xC00000FD` stack overflow): `TargetWindowDetailPanel::updateThemeColors()` reentrancy guard — `setStyleSheet` / child `setPalette` fired `StyleChange`/`PaletteChange` back into `changeEvent`, causing infinite recursion.
- Target window detail chip panel text unreadable in dark theme: replace stylesheet `palette()` text colors (often rendered black) with explicit `QPalette::WindowText` / muted caption colors and theme-aware state accents (`TargetWindowDetailPanel::updateThemeColors`).
- Target window detail panel background followed `QPalette::Base` / `AlternateBase` (white input-field colors in OS dark mode); panel/chip surfaces now use stylesheet `palette(window)` / `palette(button)` so they match the rest of the UI (`TargetWindowDetailPanel`).
- **항상 위** toggle no longer flashes the whole UI white: use Win32 `SetWindowPos` (`HWND_TOPMOST` / `HWND_NOTOPMOST`) instead of `setWindowFlags` + `show()` (`MainWindow::applyAlwaysOnTop`).
- First-run / hotkey launch stutter: `workflow.clone()` and `activateTargetWindow()` moved to the workflow worker via `WorkflowEngine::runPrepared`; hotkey first launch skips duplicate foreground activation (relies on `HotkeyManager::restoreForegroundWindow`); hotkey runs no longer call `selectFeatureById`/`refreshWorkflowEditor` during execution; repeat iterations reuse session clone with `ensureRunSessionResources(..., false)` (`MainWindow`, `WorkflowEngine`).
- ImageFind workflow success no longer leaves red miss visuals: match success is locked per row (miss updates ignored after success), completed blocks keep green ✓ styling when the next block starts, and success is committed on progress/finish (`BlockListWidget`, `WorkflowEditorPanel`, `MainWindow`).
- ImageFind workflow stuck on red miss despite **감지** peak **1.000**: consumed-region skip now applies only when multiple distinct on-screen instances exist (physical overlap merge), not when multi-scale duplicates inflate candidate count; single-target workflows accept the peak match without consumed rejection (`ImageFindBlock::trySelectImageFindMatch`, `countDistinctMatchInstances`).
- ImageFind workflow miss despite peak score above threshold: consumed match regions now use physical screen coordinates (consistent across TargetWindow vs CustomRegion haystacks), CustomRegion haystack capture uses `capturePhysicalRect`, saved ROI dimensions auto-enable `CustomRegion` on load/execute/match test, session workflow clone refreshes before every run iteration, and match test activates the target window like workflow runs (`ImageFindBlock`, `ScreenCapture`, `MainWindow`).
- Feature global hotkeys do not run workflows while the block editor dialog is open (`FeatureHotkeyGate`, `BlockEditorDialog`, `HotkeyManager`).
- Repeat/hold run restart stalls: reuse a persistent workflow worker thread (`WorkflowEngine`), cache cloned workflow/context for the run session (`MainWindow`), skip repeat-iteration log/UI churn, and cache ImageFind templates across iterations (`ImageFindBlock::cachedTemplateFor`).
- Workflow block execution highlight and match columns no longer apply to the currently selected feature when a different feature is running; block visuals update only when the displayed feature matches `m_runningFeatureId`, with state restored when switching back (`MainWindow`, `WorkflowEditorPanel::setFeature`).
- Adding a workflow block no longer registers the block when the editor is cancelled: `WorkflowEditorPanel::addBlockOfType` opens `BlockEditorDialog` first and adds to the workflow only on accept (was add-then-edit, leaving a default block on cancel).
- Feature run end stutter: `WorkflowEngine::stop()` no longer blocks the UI thread with `QThread::wait()`; shutdown paths use new `stopAndWait()` instead (`MainWindow::prepareForShutdown`, destructor). ImageFind poll sleep is interruptible in 50 ms steps so stop/hold-release responds within ~50 ms instead of up to `pollIntervalMs`; duplicate ImageFind miss highlight updates are skipped in `BlockListWidget::setActiveRow`.
- Workflow block list **기준/감지** baseline no longer stuck after ImageFind threshold edit: `WorkflowEditorPanel::refresh` reads `ImageFindBlock::threshold` from the model (with `setBlockMatchBaseline` when no run result yet) instead of cached `m_rowMatchThresholds` only.
- ImageFind retry feedback: each miss/retry emits `ImageFindMiss` and toggles the active block row flash (`BlockListWidget::notifyImageFindRetry`) instead of skipping visuals when highlight state is unchanged.
- ImageFind miss/retry row flash colors: much lower brightness and higher saturation crimson tones with light foreground text (`BlockListWidget::applyActiveRowVisuals`).
- ImageFind workflow detection mismatch vs **매칭 테스트**: use shared `ScreenCapture::captureSearchAreaForImageFind` (screen BitBlt first for TargetWindow — matches `capturePhysicalRect` templates; PrintWindow client buffer no longer used when BitBlt succeeds), activate target window on UI thread before workflow run (`MainWindow::launchWorkflowRun`), map TargetWindow match centers to client coords via DWM bounds (`ImageFindBlock::matchCenterToClickPoint`); preserve **창 지정** HWND when title unchanged, re-clone workflow each run start.
- ImageFind workflow **기준/감지** column updates on every miss retry with the peak template-match score from that attempt (`ImageMatcher::findPeakMatch`, `ExecutionContext::setLastMatchAttempt`, `WorkflowEngine` emits `blockMatchResult` on `ImageFindMiss` without thumbnail).
- ImageFind workflow match failure while peak score rounds to 1.00: `ImageMatcher::meetsThreshold` applies epsilon for OpenCV `TM_CCOEFF_NORMED` float peaks (strict `< threshold` rejected ~0.9999); workflow selection uses `trySelectImageFindMatch` with peak fallback and logs when hits are already consumed; **기준/감지** green/red follows actual match success (`blockMatchResult` `matched` flag, not threshold comparison alone); detected score shows 3 decimal places (`BlockListWidget`).
- Target window detail line not appearing after **창 지정** / **창 찾기**: moved controls into a dedicated **대상 창** group above the log (was nested under **실행**), show multi-line details with normal text color and minimum height, resolve HWND from **창 지정** even when the title field is empty (`ScreenCapture::queryWindowInfo`, `MainWindow::updateTargetWindowDetails`).
- ImageFind **ROI 선택** no longer parks the block editor off-screen (`ScreenRegionOverlay::StartPickOptions::parkHostDuringPick`); **화면에서 캡처** still parks the host before BitBlt.
- Match test overlay: confidence score labels render above each hit box in larger bold text (22 px Segoe UI) with a dark badge (`MatchTestOverlay::drawConfidenceLabel`).
- Workflow **매칭 결과** side panel removed entirely; ImageFind run feedback is shown only in the block list **매칭 점수** / **매칭** columns (`WorkflowEditorPanel`, simplified `WorkflowEngine::blockFinished` signal).

### Removed

- Block optional `label` field and editor **라벨** inputs for ImageFind and KeyPress; legacy JSON `label` keys are ignored on load and no longer written (`ImageFindBlock`, `KeyPressBlock`, `ImageFindEditor`, `KeyPressEditor`).
- ImageFind mouse-cursor ignore before template matching: removed `ScreenCapture::captureSearchAreaForMatching`, `eraseCursorFromCapture`, and cursor-region fill; `ImageFindBlock` execute and match test use `captureSearchArea` again.
- ImageFind **`ImageFindMatchTestDialog`** modal preview; replaced by in-game `MatchTestOverlay`.

### Changed

- Target window detail panel: replaced three-row metric chips with two compact inline lines (HWND/상태/프로세스/제목 · 클래스/DWM/클라/모니터); removed value elision that truncated monitor scale as `...` (`TargetWindowDetailPanel`).
- ImageFind performance: default `multiScale` is now **false** (1.0× only); workflow matching uses peak-first selection with `findAllTemplates` only when consumed regions require enumeration; miss feedback reuses the same peak (no duplicate `matchTemplate`); template scale grays and haystack grayscale are cached per poll (`ImageMatcher`, `ImageFindBlock`).
- Screen capture: DXGI Desktop Duplication is tried before GDI BitBlt for physical rect and target-window haystack capture, with BitBlt fallback (`DxgiScreenCapture`, `ScreenCapture`).
- ImageFind workflow match-success row feedback: fast glass glow pulse (~100 ms cycle, ~460 ms total) with specular vertical gradient and luminous left-edge accent on `#` column (`BlockListWidget`); removed infinite slow sine-wave fill.
- Click block execution no longer waits 30 ms after mouse move: `InputSimulator::clickAt` batches move + button down/up in one `SendInput` call (multi-click gap reduced from 50 ms to 10 ms).
- ImageFind **템플릿 캡처 단축키 (전역)** is stored in `QSettings` (`TemplateCaptureHotkeySettings`, key `hotkeys/templateCapture`); legacy `hotkeys/matchTest` and per-block JSON `matchTestHotkey` migrate once when unset; starts **화면에서 캡처** only while the ImageFind editor page is open in `BlockEditorDialog`.
- Target window detail line below **대상 창** controls redesigned as a three-row metric chip panel (`TargetWindowDetailPanel`: HWND/상태/프로세스, 제목/클래스, DWM/클라이언트/모니터) instead of a multi-line text block (`MainWindow::updateTargetWindowDetails`).
- Target window detail line adds **창 해상도(클라이언트)**, monitor number, monitor resolution, and effective DPI with scale percent for the display hosting the target window (`ScreenCapture::queryWindowInfo`, `MainWindow::updateTargetWindowDetails`).
- Feature list selection persists per project file in `QSettings` and restores on load/app start; list refresh tracks selection by feature id; hotkey runs no longer restore pre-run selection (avoids editor refresh during execution; running feature shown via rainbow highlight) (`FeatureListPanel`, `MainWindow::startFeatureRun`).
- Wait block editor: **랜덤 범위 사용** toggle shows a single **대기** ms field when off, or min~max ms range fields when on (`WaitEditor`, `BlockEditorDialog::fitToCurrentPage` on layout change).
- Feature run feedback: removed whole-panel dimming during execution (`FeatureListPanel::setEnabled`, `BlockListWidget::setEnabled`); running feature name shows a bold rainbow glow animation in the feature list (`FeatureListItemDelegate`); add/edit/delete buttons still disable while a workflow runs.
- Feature Hold run mode UI label **홀드를 누르는 동안** → **누를 동안** in `FeatureEditDialog`, `FeatureRunModeDialog`, `FeatureListPanel`, and run menu hint in `MainWindow`.
- Feature list toolbar button order: **추가**, **수정**, **삭제** in `FeatureListPanel`.
- Workflow block list column **유형** renamed to **동작**; **#**, **미리보기**, and **동작** column headers and cell text/icons center-aligned in `BlockListWidget` (preview icons via centered icon delegate).
- Removed hotkey capture hint labels from `FeatureEditDialog` and `HotkeyCaptureDialog`; binding label only.
- Mouse side-button hotkey labels: **측면 1/2** → **뒤로 가기** / **앞으로 가기** (`HotkeyBinding::displayString`, Win32 `VK_XBUTTON1` / `VK_XBUTTON2`).
- Workflow block list **미리보기** column shows drawn mouse icons for all Click block button types (`WorkflowEditorPanel`).
- Feature Hold run mode UI label renamed from **홀드** to **홀드를 누르는 동안** in `FeatureEditDialog`, `FeatureRunModeDialog`, and feature list run-mode column (`FeatureListPanel`); menu run hint updated in `MainWindow`.
- Merged **토글** run mode into **N회 반복**: 1회 equals former toggle (run once; same hotkey stops mid-run); removed **토글** from run-mode UI; JSON `"Toggle"` loads as `"RepeatCount"` and saves as `"RepeatCount"` (`FeatureRunMode`, `JsonSerializer`, `FeatureEditDialog`).
- Feature list toolbar simplified to **추가** / **삭제** / **수정**; double-click or **수정** opens **`FeatureEditDialog`** (name, hotkey, run mode) instead of separate rename/hotkey buttons and context-menu entries.
- Main window bottom panel order: **로그** above **대상 창** (swapped); removed idle **준비** label from target row; workflow/status hints use a hidden-until-needed status bar (`MainWindow::showTransientStatus`, `setPersistentStatus`).
- Main window bottom area (log + run controls) separated by a vertical splitter so log height can be adjusted and saved.
- ImageFind block editor: template preview shows pixel resolution (`해상도: W × H px`); template-capture hotkey binding and **단축키 지우기** on one row (3:1 stretch); form, template, and ROI sections center-aligned (`ImageFindEditor`).
- ImageFind block editor simplified: removed template path field, search-area combo, custom-region spin boxes, and screen-percent controls from the form; **탐색 ROI** group contains only **ROI 선택** and toggle **ROI 미리보기** buttons (Win32 semi-transparent overlay on the target window; inline thumbnail and ROI metadata label removed); template section uses **화면에서 캡처** only with **매칭 테스트**.
- Repositioned as a general-purpose window automation utility: main UI label **POE 창** → **대상 창**; default target title empty (placeholder **대상 창 제목**); overlay strings use **대상 창** instead of game-specific wording.
- Comment block removed from workflow add buttons and block-type picker; legacy `Comment` blocks in saved projects still load and edit.
- Application renamed from **poez** to **PIPBONG** (display name, executable `PIPBONG.exe`, Qt org/app name, `PIPBONG_VERSION`); legacy `%LOCALAPPDATA%/poez/poez` auto-save migrates on first launch when the new data folder is empty.
- Image matching pipeline rebuilt (`ImageMatcher`): `PreparedTemplate` with cached grayscale, `MatchOptions` / expanded `MatchResult` (center, matched size, scale), multi-scale template matching (default 0.9×/1.0×/1.1×), bounds validation, and consistent preprocessing; `ImageFindBlock` uses new API with optional JSON `multiScale` / `minScale` / `maxScale`; match-test UI shows scale and matched region size.
- ImageFind match selection: when multiple template hits exceed the confidence threshold in the search region, the top-leftmost match (smallest Y, then X) is chosen instead of the highest-confidence peak; overlapping duplicates are suppressed via non-maximum suppression; within a single workflow run, later ImageFind blocks skip already-selected regions and advance to the next top-left match (log shows `[n/total]` when multiple hits exist).
- Feature global hotkeys no longer steal focus to PIPBONG: hotkeys register on a hidden message-only Win32 host window and the previous foreground window is restored before the workflow runs; pressing the same feature hotkey again while that workflow is running stops it (`MainWindow::onHotkeyTriggered`).
- Block editor dialog: block-type selector changed from combo box to a horizontal row of toggle buttons at the top (**이미지 찾기**, **클릭**, **키 입력**, **대기**; legacy **주석** button only when editing a Comment block); `fitToCurrentPage()` sizes the stack to the **current** editor page only (fixes QStackedWidget using the largest hidden page width/height).
- Workflow block list row height reduced: template thumbnails **32×32** (was 48×48), default row height **36 px** with tighter cell padding in `BlockListWidget`.
- ImageFind block list summary no longer shows the template file path; uses label, screen-percent ROI text, or **이미지 찾기** fallback (`ImageFindBlock::summary`).
- Workflow block list: **기준/감지** column shows ImageFind threshold and detected confidence as `0.85 / 0.93` (매칭 기준 / 감지 점수) with a 32×32 cropped in-game match thumbnail in **매칭** when detection succeeds.
- Workflow block list drag reorder: animated blue insertion line with end markers shows the drop gap between rows while dragging; dragged row is dimmed until release (`BlockListWidget`).
- ImageFind execution: polls continuously until a match is found or the workflow is stopped; each miss reports **ImageFindMiss** progress to the UI; success reports **ImageFindSuccess**; workflow block list shows red **pulse** highlight (⌕) while searching, green highlight (✓) on match; removed unused `timeoutMs` / `failOnNotFound` fields; editor **재시도 간격** replaces **타임아웃**.
- Workflow editor: replaced **블록 추가** popup menu with per-type add buttons (**이미지 찾기**, **클릭**, **키 입력**, **대기**); edit/move controls grouped below; feature list panel narrowed; log panel height reduced; workflow area given more horizontal and vertical space.
- Main window run control bar: removed **실행** / **중지** buttons; run/stop remain on **실행** menu and feature hotkeys; **종료** moved to bottom-right below the target window controls.
- Main window title bar shows application version from `PIPBONG_VERSION` via `QCoreApplication::applicationVersion()` (e.g. `PIPBONG 0.1.0` or `PIPBONG 0.1.0 - project.json` when a file is open); removed **자동 저장** suffix.
- Project documentation consolidated into this single `AGENTS.md` file; removed separate `CHANGELOG.md`, `HANDOVER.md`, and `README.md`.

### Added

- **`FeatureEditDialog`**: unified feature editor (name, hotkey capture, run mode, repeat count); opened on list double-click or **수정** button; feature list toolbar reduced to **추가** / **삭제** / **수정** only; **홀드** run mode repeats the workflow while the bound key is held and stops on key release.
- Feature hotkeys support **mouse buttons** (left/right/middle/side) with optional Ctrl/Alt/Shift; click the hotkey label in **`FeatureEditDialog`** to arm capture, then the next key or mouse button is bound (`HotkeyCaptureDialog` uses the same label-click pattern); mouse-only bindings ignore unrelated keyboard modifiers at runtime and do not store accidental modifiers on capture; global mouse bindings use a low-level mouse hook (`HotkeyManager`) because `RegisterHotKey` is keyboard-only.
- **`UiStateManager`**: persists main-window geometry/maximize state, splitter positions (feature/workflow, main/log, block-list/tools), and block-list column widths via `QSettings` (`ui/state/*`); debounced auto-save on layout changes and flush on exit.
- Click block editor UX: **직전 매칭** hides the coordinate group and shows a short hint; **고정 좌표** uses a compact **좌표** group; **클릭** group puts **버튼** and **동작** on one row; count control removed from the editor; embedded layout uses content-sized width (no forced stretch); `BlockEditorDialog::fitToCurrentPage()` resizes the dialog to the active editor page.
- ImageFind ROI preview overlay: **ROI 미리보기** toggles `RoiPreviewOverlay` — semi-transparent Win32 overlay on the target window with green ROI highlight (click-through, Esc to close); `ScreenCapture::searchAreaPhysicalRect` resolves ROI bounds.
- Workflow run visual feedback: executing block row highlighted in amber with **▶** prefix and bold text; failed block shows red highlight with **✕**; active row scrolls into view; highlight restored after list refresh and cleared when the run finishes.
- Workflow block list run feedback: fast ~100 ms glass glow pulse for ImageFind miss/success/failed; success/failed highlights auto-clear (~460–640 ms); vertical specular gradients and luminous edge accents replace flat row fills (`BlockListWidget`).
- Workflow block list execution/drag feedback colors desaturated to softer pastels (running, miss pulse, success, failed, drop insertion line).
- Target window click-to-pick: **창 지정** button on the main window runs `WindowPicker` (crosshair cursor, global click selects top-level window, Esc cancels); fills **대상 창** title and caches `HWND` via `ScreenCapture::setTargetWindow` for capture and workflows.
- Click block **현재 위치** target (`ClickTarget::CurrentPosition`, JSON `target: "CurrentPosition"`): clicks at the mouse cursor position when the block runs; optional client-coordinate mode via `useClientCoordinates` (`ClickEditor`, `InputSimulator::getCursorScreenPosition`).
- Click block mouse action selector: **클릭** / **홀드** / **릴리즈** in `ClickEditor` (`ClickAction` in `InputSimulator`, JSON `action`: `Tap`/`Down`/`Up`); hold/release move to target then send button down/up only.
- ImageFind **화면 비율 (%)** search area: define detection ROI as X/Y/W/H percentages of the virtual desktop; JSON `searchArea: "ScreenPercent"` with `percentRegion`; ROI preview and match test supported.
- Agent docs for Win32 screen-region overlay: `.cursor/rules/screen-capture-overlay.mdc` (mandatory pattern — no Qt widget overlay regression).
- Workflow block list template thumbnails: **미리보기** column in `BlockListWidget` shows a 48×48 scaled preview for ImageFind blocks with a resolved template PNG; empty when no template or file is missing; refreshes on edit, capture, and project-directory change.
- Workflow block list drag-and-drop reordering: row drag in `BlockListWidget` with drop indicator and tooltip, `Workflow::moveBlock`, model sync via `workflowModified`, disabled while a workflow is running.
- ImageFind ROI and match-test preview (`RoiPreviewWidget`, `ImageFindPreviewDialog`, `ImageFindMatchTestDialog`): inline haystack preview with green ROI overlay, **ROI 미리보기** dialog with draggable custom region on full-screen capture, **매칭 테스트** dialog with success/failure indicator, confidence score, and match rectangle; `ImageFindBlock::captureRoiPreview` / `testMatch` helpers and `OpenCvQtUtil` for cv::Mat display.
- `CaptureConfirmDialog` after screen-region overlay pick: scaled template preview, selection metadata (dimensions, channels, estimated PNG size, average brightness), OK/Cancel before saving to `templates/`.
- Per-feature global hotkey binding to run workflows: `HotkeyManager` (`RegisterHotKey` / `WM_HOTKEY`), `HotkeyCaptureDialog`, feature list **단축키** button / double-click / context menu, hotkey display in list, JSON persistence under `hotkey`, duplicate-binding warning.
- Exit button in the run control bar and unified shutdown path (`MainWindow::onExitRequested` / `prepareForShutdown`: stop workflow worker, dismiss capture overlays, flush auto-save); confirm exit only when a workflow is running.
- AI governance docs: this file, `.cursor/rules/`, and changelog baseline.
- Single version source via `PIPBONG_VERSION` compile definition from CMake.

### Fixed

- Feature **홀드** run mode now repeats the workflow while the hotkey stays pressed and stops on release; fixed repeat restart blocked because `WorkflowEngine::finished` fired before `m_running` was cleared (`WorkflowEngine::onWorkerFinished`); fixed release stutter from a race where `onEngineFinished` restarted the workflow after the hook had already cleared hold state — hold continuation now defers via `QTimer::singleShot(0)` and reads synchronous hook `keyDown`/`buttonDown` via `HotkeyManager::isHoldBindingDown` instead of `GetAsyncKeyState`.
- ImageFind `CustomRegion` / `FullScreen` / `ScreenPercent` last-match click coordinates: map haystack-relative match centers to target-window client coordinates (or screen coordinates when no target window) so **직전 매칭** clicks land on the correct instance after ROI search.
- Screen region overlay Esc cancel: `ScreenRegionOverlay` installs a low-level keyboard hook during pick and posts cancel to the overlay HWND so Esc works when the target game steals focus; `RegisterHotKey` failure is handled; `dismissAll()` routes through `finishPick(false)` to restore the parked host.
- Workflow block drag-and-drop row vanishing: `BlockListWidget::dropEvent` now accepts with `Qt::IgnoreAction` so Qt `InternalMove` does not `clearOrRemove()` the source row; `blockRowsReordered` always fires after `startDrag` and `WorkflowEditorPanel` always `refresh()`es (model move only when indices differ).
- Screen capture overlay click-through and misplacement: replace Qt translucent widget with a Win32 topmost layered popup positioned in physical pixels over the POE DWM bounds; `RegisterHotKey` for reliable Esc cancel; native mouse capture for drag selection.
- Workflow block list drag reorder: defer `blockRowsReordered` until after `QTableWidget::startDrag` returns so Qt's post-drop `clearOrRemove()` no longer strips a row after `WorkflowEditorPanel::refresh()`; disable `Qt::ItemIsDropEnabled` on row items so drops target between rows.
- Screen capture overlay misplacement and dead mouse input: set per-monitor DPI awareness before `QApplication` init, position the overlay with native `SetWindowPos` in physical pixels over the POE window (instead of mismatched Qt `setGeometry` conversion), hide the host top-level editor dialog during pick, and map selection drawing via widget `devicePixelRatio()`.
- Screen capture overlay architectural rewrite: replaced nested `QEventLoop` / modal hide-restore hacks with async `ScreenRegionOverlay::startPick(host, callback)` — modeless top-level overlay over POE window bounds only, synchronous overlay teardown, host editor restored before confirm dialog; ESC and drag selection work without leaving invisible windows or blocking clicks.
- DPI mismatch between overlay selection and saved template capture: convert Win32 physical window bounds to Qt logical geometry for overlay placement, then map drag selection back to physical pixels via per-monitor `devicePixelRatio()` before `ScreenCapture::captureScreenRect` BitBlt.
- Residual screen capture position offset after Qt `devicePixelRatio()` conversion: centralize physical↔logical mapping in `ScreenCapture` via Win32 `PhysicalToLogicalPointForPerMonitorDPI` / `LogicalToPhysicalPointForPerMonitorDPI` (target window as DPI reference), track overlay selection in physical pixels with `GetCursorPos`, and capture through `capturePhysicalRect`.
- Screen capture template not saved after overlay pick: run `ScreenCapture::capturePhysicalRect` before restoring the hidden block editor host (BitBlt was capturing the editor window instead of the game), defer `CaptureConfirmDialog` and PNG save to the next event-loop tick after host restore, and call `ImageFindEditor::apply()` immediately after a successful capture save.
- Block editor closing after screen capture: `ScreenRegionOverlay::startPick` called `hide()` on `BlockEditorDialog` during `exec()`, which exits Qt's modal event loop with `Rejected`; park the host off-screen instead (`parkHostOffScreen` / `restoreHost`) so the editor stays open and template preview updates persist.

## [0.1.0] - 2026-06-21

### Added

- Initial C++/Qt6 desktop app for Path of Exile block-based automation.
- Feature list and workflow editor with block types: ImageFind, Click, KeyPress, Wait, Comment.
- Workflow engine with threaded execution, stop support, and runtime logging.
- Screen capture with multi-strategy fallback (PrintWindow, screen BitBlt, full-screen crop) for GPU-rendered games.
- Screen region overlay picker for in-game template capture (`ScreenRegionOverlay`).
- Template storage under project `templates/` directory.
- JSON project save/load via `JsonSerializer`.
- Korean UI localization (`QLocale::Korean`, `tr()` strings, Korean block log messages).
- Auto-save to `%LOCALAPPDATA%/poez/project.json` with 800 ms debounce and restore on startup.
- CMake preset and vcpkg dependencies (Qt6, OpenCV4, nlohmann-json).

### Fixed

- Black screen capture for borderless/windowed POE via DWM extended frame bounds and capture fallbacks.
- Overlay capture freeze by deferring confirm/capture out of mouse-release reentrancy.
- Immediate template confirm on mouse release (no Enter key required).

### Changed

- Default project directory moved from Documents to `QStandardPaths::AppDataLocation`.

---

## 12. Risk and Legal Notices

Using automation tools with Path of Exile may violate the game's **Terms of Service** and can result in account penalties. **Use at your own risk.**

This warning must remain in [§1 Project Overview](#1-project-overview) and user-facing materials. Do not remove it.

**Technical risk:** Administrator-elevated POE blocks input from non-elevated PIPBONG (see [overlay limitation](#known-limitation)).

---

## 13. Cursor Rules Summary

Always-applied rules live in `.cursor/rules/`. Essential content is inlined here and in sections above.

### `ai-governance.mdc`

- **100% AI-maintained** codebase.
- User replies: Korean. Code/docs/changelog: English. UI: Korean. JSON types: English.
- After every task: append `[Unreleased]` bullets, then **bump version before closing** ([§10](#10-versioning-policy)); minimal diffs.
- **Task close summary:** final reply **원인 / 해결 / 이번에 할 일 / 앞으로 할 일 / 한줄 / 로드맵** ([§9.7](#97-task-close-user-summary-mandatory--agents-only), `task-close-summary.mdc`).
- **User preference profile:** read and append [§9.5](#95-user-preference-profile-cumulative--agents-only) (cumulative; no separate style files).
- **Regression mistake log (오답노트):** after user-confirmed multi-attempt bug fixes, append [§9.6](#96-regression-mistake-log-오답노트--agents-only) + §8.x pattern in the same task.
- Primary documentation: **this file (`AGENTS.md`) only**.

### `immediate-handover.mdc`

- Same-task handover in AGENTS.md (not changelog-only); includes user preference signals → §9.5 append.

### `changelog-versioning.mdc`

- Append `[Unreleased]` bullets in [AGENTS.md §11](#11-changelog-and-version-history) while implementing; **mandatory patch bump** before closing every completed user task ([§10](#10-versioning-policy)).
- Version source: `CMakeLists.txt` only.

### `screen-capture-overlay.mdc`

- Win32 overlay pattern is **mandatory** for in-game template capture.
- Full rules in [§8.1](#81-win32-screen-region-overlay-mandatory--do-not-regress).
- Do not regress to Qt widget overlay without explicit approval and regression testing.

### `ux-regression-checklist.mdc`

- Manual Windows checks for template capture, cursor visibility, dialog placement, and teardown order.
- Full checklist in [§8.5](#85-template-capture-and-post-pick-ux-mandatory--manual-verify).

### `qt-changeevent-stylesheet.mdc`

- Never call `setStyleSheet` from `changeEvent` on `StyleChange` (stack overflow `0xC00000FD`).
- Full rules in [§8.4](#84-qt-stylesheet-and-changeevent-mandatory--no-startup-crash).

### `physical-keyboard-preservation.mdc`

- User-held modifiers before a feature session must not be released on loop end; PIPBONG-applied keys are restored via tracked `m_pipbongHeldVirtualKeys`.
- Full rules in [§8.6](#86-physical-keyboard-state-during-workflow-runs-mandatory--do-not-regress): no `AttachThreadInput`, guarded modifier `SendInput`, session key tracking + `restoreRunKeyboard`, hotkey swallow in hooks, no blind keyboard sync.

### `task-close-summary.mdc`

- **Mandatory** final reply **원인 / 해결 / 이번에 할 일 / 앞으로 할 일 / 한줄 / 로드맵** after every completed task ([§9.7](#97-task-close-user-summary-mandatory--agents-only)).

### `architecture-stabilization-roadmap.mdc`

- **Mandatory** before run/session/foreground/hotkey/MainWindow stability work — execute phases **R0–R7** from [§8.21](#821-architecture-stabilization-roadmap-mandatory--ai-execution); update progress tracker when a phase advances.

### `hold-mode-latch.mdc`

- **홀드** continuation polls use `isHoldBindingStillActiveForRun` — never `reconcileHoldBindingDown` (no mid-hold `hotkeyHoldEnded`).
- Full rules in [§8.20](#820-hold-mode-latch-and-run-continuation-mandatory--do-not-regress). Mistake log: [§9.6](#96-regression-mistake-log-오답노트--agents-only).

### `alt-tab-hotkey-foreground.mdc`

- Alt+Tab away/back must not leave feature hotkeys dead; reset hook latch on Alt release + linked-target foreground return; foreground sync via `onForegroundWindowChanged` (WinEvent → queued slot).
- Full rules in [§8.15](#815-alt-tab-foreground-sync-and-feature-hotkey-latch-mandatory--do-not-regress). Wrong-answer history: [§9.6](#96-regression-mistake-log-오답노트--agents-only).

### `drag-adjust-numeric-input.mdc`

- Default numeric inputs: `DragAdjustSpinBox` / `DragAdjustDoubleSpinBox` — no arrows; horizontal drag to adjust.
- Full rules in [§8.7](#87-drag-adjust-numeric-input-mandatory-default).

### `build-policy.mdc`

- **Task close:** `.\scripts\build-release.ps1` only when C++/headers/`CMakeLists.txt` changed; skip docs/rules-only.
- **Version bump close:** mandatory `git push` + `create-github-release.ps1` ([§3.6](#36-github-backup-and-release)).
- Full policy in [§3](#3-build-and-run), [§3.2](#32-no-full-rebuild--vcpkg-lock-prevention-mandatory). **IDE/F5:** [§3.1](#31-ide--cursor-build-workflow-mandatory--do-not-regress) + `ide-build-workflow.mdc` + `no-full-rebuild.mdc`.

### `ide-build-workflow.mdc`

- **Mandatory** Cursor/VS Code workflow: `scripts/build-release.ps1`, tracked `.vscode/tasks.json` + empty `launch.json`, CMake Tools fully off, F5 → Build and Run task.
- Full rules and recovery in [§3.1](#31-ide--cursor-build-workflow-mandatory--do-not-regress) and [§8.8](#88-ide--cursor-build-workflow-mandatory--do-not-regress).
- Never re-enable CMake Tools configure-on-F5, CodeLLDB as daily F5, or remove `.vscode` from git.

### `f5-build-and-run.mdc`

- **Mandatory** F5 path: `config.pipbong.f5BuildAndRun` → `workbench.action.tasks.test` → **Build and Run** → `Started PIPBONG.exe`; empty `launch.json`; dual-Cursor safe (v0.8.224+).
- Full rules in [§3.1 F5 daily run](#f5-daily-run-mandatory--no-debugger) and [§8.8](#88-ide--cursor-build-workflow-mandatory--do-not-regress).

### `dual-cursor-isolation.mdc`

- Parallel Cursor windows: `ensure-dev-isolation.ps1`, wait-not-kill vcpkg lock, workspace-gated F5, local `recover-ide-build.ps1` default.
- Full handover: [§3.1 Dual Cursor windows](#dual-cursor-windows-parallel-projects).

### `no-full-rebuild.mdc`

- **Hard bans** on `cmake --preset` when `build/` exists, parallel configure, CMake Tools tasks.
- Recovery: `.\scripts\recover-ide-build.ps1`. Full rules in [§3.2](#32-no-full-rebuild--vcpkg-lock-prevention-mandatory).

### `list-column-header-resize.mdc`

- Feature list + workflow block list column header resize uses shared `ListColumnHeaderWidget` — not stock `QHeaderView` Interactive/Stretch.
- Full rules in [§8.11](#811-list-column-header-resize-mandatory--do-not-regress). **Code reference:** git tag **`v0.8.141`**.

### `program-settings-dialog.mdc`

- **프로그램 설정:** subset of the program-wide settings/edit layout policy — grouped `QGroupBox`, tooltips only.
- Full rules in [§8.13](#813-settings-and-edit-dialogs-mandatory--grouped--tooltips); general policy: `.cursor/rules/settings-edit-dialog-layout.mdc`.

### `settings-edit-dialog-layout.mdc`

- **All** settings and edit dialogs: options grouped by category/kind in `QGroupBox`; detail on tooltips; scroll for long forms; shared `UiSettingsLayout.h`.
- Full rules in [§8.13](#813-settings-and-edit-dialogs-mandatory--grouped--tooltips).

### `app-stutter-profiling.mdc`

- **Mandatory** for PIPBONG app lag / UI stall diagnosis — **`app-stutter/latest.md`** only (single unified profiler).
- Full rules in [§8.14](#814-app-stutter-profiling-mandatory--pipbong-lag--ui-stall-diagnosis).

### `live-session-log.mdc`

- **응답없음** / force-kill when crash UI missing: read **`live-session/latest.log`** first (always-on log).
- Full rules in [§8.18](#818-live-session-log-mandatory--응답없음--force-kill-diagnosis).

### `feature-list-groups.mdc`

- Feature list **그룹**: `FeatureGroupMutation` + `FeatureListViewModel` — no refresh-time repair or name merge.
- Full rules in [§8.19](#819-feature-list-groups-mandatory--do-not-regress).

### `brief-korean-replies.mdc`

- **Mandatory** default chat style: plain Korean, minimal length, no jargon — especially log/diagnosis readouts.
- Full preference: [§9.5](#95-user-preference-profile-cumulative--agents-only).

### `explain-before-fix.mdc`

- On user **problem reports**: investigate, then plain Korean **증상 → 원인 추정 → 해결 방향 → 다음 조치** before code/build fixes.
- Full preference: [§9.5](#95-user-preference-profile-cumulative--agents-only); exception noted in `brief-korean-replies.mdc`.

### `task-close-summary.mdc`

- **Mandatory** at every completed task: final reply **원인 / 해결 / 이번에 할 일 / 앞으로 할 일 / 한줄 / 로드맵** (beginner Korean; **로드맵** last = §8.21 tracker).
- Full policy: [§9.7](#97-task-close-user-summary-mandatory--agents-only).

### `brief-korean-replies.mdc`

- **`UpdateLog/update_log.md`** — user-facing Korean changelog; linked from `README.md`.
- **Patch-decade blocks** (e.g. `v0.8.60–0.8.69`); append within block or open new block at decade boundary.
- Updated on **every version bump** alongside AGENTS.md §11; see `changelog-versioning.mdc`.

---

_Last consolidated: 2026-07-29. Current application version: 0.8.401._
