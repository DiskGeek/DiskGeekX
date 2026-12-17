# Disk Geek X

**English** | [简体中文](README.zh-CN.md)

A native Windows disk usage analyzer built with **Rust + egui**. It reads the NTFS `$MFT` directly, ranks every file and folder on a volume within seconds, and exports the results as CSV / JSON for scripts and AI agents.

**[Download the latest release](https://github.com/DiskGeek/DiskGeekX/releases/latest)** — a single `DiskGeekX.exe` (~5.2 MiB), no installer or runtime required.

Free for personal and other noncommercial use. Commercial or organizational use requires a commercial license — email **diskgeekx@gmail.com** or see [COMMERCIAL.md](COMMERCIAL.md).

> Internal identifiers keep the early codename `spacelens` (crate/lib name, `spacelens.*` schemas, `%APPDATA%\SpaceLens` settings directory, `SPACELENS_*` environment variables) so existing scripts and configurations survive the product rename.

---

## Features

| Capability | Details |
|---|---|
| **NTFS MFT fast scan** | Reads `$MFT` directly: 512 records per batch, double buffering plus a background parser thread, no directory-tree walk. **Requires administrator privileges.** |
| **Directory-walk fallback** | Degrades automatically for non-admin sessions, non-NTFS volumes, network drives, and subdirectories; the status bar states the reason. |
| Results browser | Six-column table (name / size / allocated / files / % of parent / modified) with sorting, filtering, expand-collapse, and double-click expansion. |
| Treemap | Squarified layout; click to select, double-click to drill down, breadcrumb navigation, draggable splitter. |
| Filtering | Wildcards, extensions, and substrings combined as a union; ancestors expand automatically, matches are highlighted, `Esc` clears. |
| Export | The GUI "Export CSV" action and CLI `--csv` produce the legacy 8-column CSV; use CLI `--out` when you need `path_abs`, `reclaim_class`, and the matching JSON report. CSV is UTF-8 with BOM. |
| Context menu | Built-in menu in both the table and the treemap: reveal in Explorer, copy path/name, exclude for this session / always exclude (permanent entries are saved to settings), delete to the Recycle Bin (native confirmation first), and the native Windows Shell menu. |
| Settings | One gear button opens a settings window with Language, Theme, Exclusions (view/restore/scope switching), Check for updates, and About (product, version, copyright, contact email). |
| Localization | 15 UI languages, switchable in Settings (follow system or an explicit language). `SPACELENS_LANG` remains a diagnostic override. |
| Portable mode | Drop a `DiskGeekX.portable` marker next to the EXE and settings are written beside it. |
| Auto-update | Background check at startup (24-hour throttle) or a manual check → download → SHA-256 verification → in-place EXE replacement on restart. The previous version is kept as `.old` for manual rollback; if the program folder is not writable, the app falls back to a manual download. |

**Write boundary**: scanning and browsing never modify the scanned entries. The **GUI** context menu can, after an explicit user confirmation, move one item to the Recycle Bin or run a command from the native Windows Shell menu. The **CLI / Agent contract remains read-only**: no delete, move, or rename is exposed there. Exports, settings, and diagnostics still write their own output files.

## Building

Prerequisites: Windows 10 1709+ / Windows 11 and [Rust](https://rustup.rs) (stable).

```powershell
cargo build --release      # output: target\release\DiskGeekX.exe
cargo test                 # unit + integration tests
```

Toolchain choice:

- **GNU target** (`x86_64-pc-windows-gnu`, the default here): requires mingw-w64 on `PATH` (`x86_64-w64-mingw32-gcc` and `windres`). `.cargo/config.toml` enables static linking and `-Wl,--no-insert-timestamp` for reproducible builds.
- **MSVC target** (`x86_64-pc-windows-msvc`): only Rust + VS Build Tools, no MinGW needed. The EXE icon and VERSIONINFO resource are skipped in that case (`build.rs` only warns when `windres` is missing).

If the repository contains a `.toolchain/` directory (some development setups ship a portable toolchain), `. .\scripts\env.ps1` activates it for the current session; otherwise the script falls back to the system Rust installation.

## Release acceptance

Before every public release, run the automated checks against the actual distribution package and complete the mandatory manual items. See the [internal release acceptance plan](docs/RELEASE-ACCEPTANCE.md) for the process, commands, and release criteria.

## Running

```powershell
.\target\release\DiskGeekX.exe              # no arguments = GUI
```

**Any command-line argument switches to CLI mode** (no window), for scripts and AI agents.

## Command line

```text
DiskGeekX.exe <TARGET> <OUT.csv> [--top N] [--report R.json] [--mode mft|dir|auto]
DiskGeekX.exe --scan <TARGET> --out <OUT.csv>
DiskGeekX.exe --scan <TARGET> --csv <OUT.csv>        # legacy 8-column CSV
DiskGeekX.exe --print-contract <OUT.json>            # dump the contract, no scan
DiskGeekX.exe --check-update <OUT.json>              # check for updates, write JSON, no window
```

`--check-update` exit codes: `0` the query succeeded (up to date or update available, see `status`) / `1` network, manifest, or disk error / `2` bad arguments.
`status` is `up_to_date`, `update_available`, or `error`; the schema is `spacelens.update-check/1`.

| Argument | Description |
|---|---|
| `<TARGET>` | Volume `C:` / `C:\`, or a directory (relative paths resolve against the startup working directory). |
| `<OUT.csv>` | Output CSV; the report path defaults to the same name with a `.json` extension, overridable with `--report`. Outputs must use distinct paths; if the default report path collides with the CSV, the exit code is `2`. Parent directories are created automatically. |
| `--top N` | Write only the N largest rows (**N includes the root row**). Totals in the report stay complete, but `id/parent` are incomplete after truncation and the tree cannot be rebuilt. |
| `--mode` | `auto` (default) / `mft` (admin + local NTFS required) / `dir` (always available). |
| `--include-metafiles` | Keep NTFS metafiles (`$MFT`, `$Extend`, …); they are pruned by default. |
| `--progress-trace <tsv>` | Diagnostics: write every progress event as `elapsed_ms<TAB>done<TAB>total`. |

Exit codes: `0` success / `1` runtime error / `2` bad arguments / `3` cancelled. Detailed argument errors are written to `%TEMP%\spacelens-cli-error.txt`.

CSV (`--out`) columns: `id,parent,name,size,alloc,files,mtime,attrs,path_abs,reclaim_class`. Even when scanning a relative directory, `path_abs` and the report's `target_abs` are absolute; `target` preserves the original argument.
`reclaim_class` is a factual classification based on path and file name (`system_protected` / `cache` / `temp` / `log` / `installer` / `large_old` / `unknown`). It is **reference material for cleanup tools, not a deletion recommendation**; the CLI has no delete capability (only the GUI can delete, with confirmation).

The full contract for AI agents (report fields, `reclaim_class` semantics, parent/child de-duplication, and the hard gate that deletion requires user confirmation) is in **[AGENTS.md](AGENTS.md)**.

## Project structure

```
src/
  main.rs            startup wiring (GUI entry point)
  lib.rs             library entry point (also used by tests/)
  cli.rs             command-line entry point
  app.rs             app state, event pump, drive enumeration, export, recent scans
  model.rs           Entry / Tree data model and post-order aggregation
  scan/              MFT parsing, volume probing, double-buffered scan loop, tree building, directory-walk fallback
  ui/                egui UI (theme / home / command bar / table / treemap / menu / status bar)
  i18n/              translation keys and per-language strings
  export.rs          JSON / CSV export and formatting helpers
  reclaim.rs         reclaim class classification (pure functions)
  report.rs          agent report and self-describing contract
  settings.rs        settings persistence
  update/            auto-update (manifest, WinHTTP, SHA-256, download, replace/rollback)
scripts/             developer scripts (toolchain activation, window screenshots, GUI input driving)
tests/               MFT end-to-end, robustness fuzzing, export and cancellation integration tests
docs/ARCHITECTURE.md module responsibilities and data flow
```

## Tests

```powershell
cargo test
```

`tests/mft_end_to_end.rs` drives the full "parse → build tree → aggregate" path with byte-level MFT records; `tests/mft_robustness.rs` feeds 4000+ malformed inputs to prove the parser never panics; additional integration tests cover export, cancellation, and progress denominators.

## Reproducible builds

`.cargo/config.toml` passes `-Wl,--no-insert-timestamp`, and `build.rs` zeroes the COFF timestamp of the resource object. **The same machine, toolchain, and source** reproduce a byte-identical EXE; cross-machine bit-level reproducibility is not verified.

## Known limitations

- **MFT scanning requires administrator privileges**; a standard user session falls back to the directory walk, which is an order of magnitude slower.
- The directory walk cannot obtain real allocated sizes, so the `alloc` column approximates them with logical size (only `mft` mode reports true values).
- `dir` mode counts directory entries, so hard links may be counted more than once; reparse points such as junctions are flagged but not entered. Totals do not share the accounting basis of Windows volume-used space, and the gap varies by volume — do not promise reclaimable space from them.
- `FSCTL_GET_NTFS_FILE_RECORD` single-record fallback is not implemented: records whose MFT run cannot be located are counted as `skipped`.
- A scan is a point-in-time approximation, not consistent with concurrent writes; there is no snapshot mechanism.
- Depends on the UCRT (`api-ms-win-crt-*`) shipped with Windows 10 1709+ / Windows 11; Windows 7 / 8.1 need the UCRT update first.
- A full CSV for a large volume can be big (about 670k rows / ~237 MB); check free space first, or explore with `--top`.
- **The auto-update source must be configured at build time** (`DGX_UPDATE_URL`). When unset, automatic checks are skipped silently and a manual check reports "update source not configured".
- Versions before 0.6.0 have no updater and cannot be upgraded by this feature; the first usable path is 0.6.0 → later releases.
- Update packages are not code-signed (HTTPS + SHA-256 only), so the first run may trigger SmartScreen or antivirus prompts.

## License

Free for personal and other noncommercial use under the [PolyForm Noncommercial License 1.0.0](LICENSE). Commercial or organizational use requires a separate commercial license — email **diskgeekx@gmail.com** or see [COMMERCIAL.md](COMMERCIAL.md) for what is covered.
