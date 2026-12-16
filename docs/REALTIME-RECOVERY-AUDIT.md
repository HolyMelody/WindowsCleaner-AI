# Dustless realtime and recovery audit

Baseline: commit 6a1bbf46. This report combines static review, isolated log analysis, and proposed fault-injection cases. It contains no real-user-path deletion results and no measured UI frame-time results.

## Rolling integration status — 2026-12-15

This section records later implementation; the findings below describe the baseline. 2026-12-17 re-check: HEAD is `8bffd24`; only statements re-verified against git records, existing local logs and read-only preview screenshots are annotated in place, and no heavy build/test was newly run this round.

| Owner | Exclusive scope | Upstream / assumption | Delivered or next minimal result | Stop condition |
| --- | --- | --- | --- | --- |
| A0 coordinator | Main worktree; native build scripts and integration | Frozen executor commits; one heavy validation slot | UI `6da29bb`, build identity `dda879e` + mutex `9f76448`, Tauri safety `12d630e` + `d45407a`, native recovery `dca7fe0` integrated; native rollback non-overwrite restore `a21b225`; half-finished cleanup `787096f`; disk preview 49px viewport alignment `dbe9d5e`; release-fast local verification profile `92ee254` with figures in `docs/BUILD-SPEED.md` (`32140c2`); optional GCC-driver lld switch `495a40e`, full-clean figure `8bffd24` | Candidate tests and Release artifact with matching build record, then read-only UI acceptance |
| A1 | UI worktree, `native/ui/*.slint`; `scripts/test-native-ui-readiness.ps1` | Exact final native artifact needed for GUI | UI compile check passed; readiness script integrated as `cd9156d`, with 13 reported metadata fixtures passing; release candidate `dbe9d5e` passed readiness 17/17 (`READY_FOR_MANUAL_GUI_REVIEW`, exit 0; local untracked `.tools/tmp/rc-readiness-dbe9d5e.json`), and read-only `--disk-preview` captures at default and 960×620 show complete row alignment without half-cut rows or action-bar overlap (`.tools/tmp/rc-preview/`); manual GUI review remains pending | Runtime UI check after artifact is supplied; no extra build |
| A2 | I/O worktree, `move_engine2/{mod,journal,known_txn}.rs` | Known-folder operations tested through injected adapters | Frozen `3bd8341`; first two tests passed; final four-test suite includes missing-entry/type/empty-directory and pointer-failure cases | Final combined targeted test; no claim of throughput improvement |
| A3 / A0 takeover | Scan worktree production changes copied into A0; Tauri `advanced`, `analysis`, `recycle` | Full Tauri offline build cannot resolve `tauri`; A3 session failed after first commit | Fail-closed recycling, correct success accounting, durable move record, offline/third-path Undo refusal, process mutex and Shell path conversion | Helper validation and static command-call ordering; do not present it as native or Tauri end-to-end acceptance |
| A4 | Audit worktree; `scripts/test-tauri-safety-isolated.ps1` only | Current production sources passed with `-RepoRoot`; no real registry/bin calls | Script integrated as `ac07bd6`; `-PrepareOnly` generated all 15 original helper tests and a source SHA manifest | Cargo remains unrun; helper tests do not cover async Tauri commands/events or native/Slint UI |

Native validation command: `CARGO_BUILD_JOBS=1`, then `pwsh -NoProfile -File scripts/native-dev.ps1 -Action test -Filter known_txn::tests::`. DUST-01 verified frozen clean source `6cf1c04d8d194c61ee2988b4e093db5aea72173a` on December 15, 2026, from 19:41:33 to 19:50:04 (UTC+08:00): wrapper exit 0, 4 passed, 0 failed, 116 filtered; build 8m23s, test runtime 0.35s. Full local log: `native/testlogs/dust-01-known-txn-6cf1c04.log` (2026-12-16 check: this log is neither tracked nor present in the current worktree — `git ls-files native/testlogs` and `ls native/testlogs` both lack it; the four-test figure above cannot be re-verified from this worktree). The earlier two-test result is superseded by this four-test result.

A2's later test-only commit `b47edd4` adds a third-party pointer preservation fixture. It is separately delivered and has not been integrated or executed in DUST-01; its status must not inherit the four-test result. 2026-12-16 check: `git cherry HEAD b47edd4` marks `b47edd4` with `+` (patch not present at HEAD); the integrated equivalent `3bd8341` / `dca7fe0` is already in HEAD.

Native production sources did change after DUST-01: commit `a21b225` (`[代码] 回滚改为不覆盖还原：文件用 create_new、目录合并补缺`) modified `native/src/health/fix.rs` (128 insertions, 2 deletions; plus `.gitignore`); `787096f` (`[代码] 还原失败清理半成品：…`) modified the same file again (+134/−8) and added the latter two tests. At HEAD the `restore_tests` module lists four tests: `restoring_file_preserves_a_newer_target`, `restore_file_cleans_half_finished_target_when_copy_fails`, `restoring_tree_merges_missing_entries_without_replacing_existing_files`, `restoring_tree_failing_keeps_preexisting_files_and_no_half_products`. A local untracked log `.tools/tmp/fix-test.log` records `test result: ok. 4 passed; 0 failed; 120 filtered out` (0.12s). This round did not re-run cargo; the result is cited from that existing log only. The earlier "sources remain unchanged after DUST-01" statement is superseded by this.

The optional Tauri helper harness `scripts/test-tauri-safety-isolated.ps1 -RepoRoot <repo> -PrepareOnly` generates a temporary crate and `source-manifest.json`; preparation was successful on this source tree, but no Cargo tests were run. Its manifest records the exact three source hashes and the extracted 3/5/7 test counts. The harness is not evidence for Tauri command integration or the shipped Rust + Slint application.

Delivered production changes are committed locally and integrated incrementally. Heavy builds/tests are serialized; read-only reviews and independent script preparation continue in parallel. 2026-12-17 check: both `gitee` and `origin` `codex/dustless-archive` remotes are at `dbe9d5e`; commits after it (`7b3b380`, `92ee254`, `32140c2`, `495a40e`, `8bffd24`) are not pushed yet. This status does not claim a remote push.

Remaining acceptance gaps: manual GUI review of the `dbe9d5e` candidate, actual UI runtime check, real Shell recoverability, measured UI frame intervals, and credible before/after throughput comparisons. A release-candidate artifact and readiness record exist, but no manual GUI review or frame-time measurement has been done. Known-folder external-write races and journal-write failures after successful source removal remain conservative recovery limitations; data preservation is not a proof of automatic recovery.

## Product paths

- The local default in scripts/build-local.ps1 describes Dustless as the Rust + Slint app and invokes scripts/native-dev.ps1 -Action release. The native crate produces omnisweep-native.exe and copies it to Dustless.exe.
- GitHub Actions build.yml runs pnpm tauri build, uploads src-tauri/target/release/wc.exe, and packages WindowsCleaner.zip. release.yml reuses that workflow to publish the zip. Tauri safety findings below apply to that public Release path. These build paths do not establish which binary any individual user currently runs.
- React/Tauri progress and DiskPanel findings apply to the Tauri route. Native Slint is the local-default Dustless route. Native Disk is a scan/cleanup page without per-row migration navigation; Move2 is a separate pane. Tauri DiskPanel's per-row Migrate action only opens Advanced and does not carry the selected row as context.

## Prioritized findings

### P1 — Tauri recycle safety and deletion accounting

At baseline, src-tauri/src/recycle.rs falls through to permanent deletion when recycling is disabled or send_to_bin fails. src-tauri/src/analysis.rs ignores some delete errors and can report estimated freed bytes. Expected assertions for an isolated fixture: when the recycle policy is active, a send failure returns an error, the original fixture and contents remain, permanent-delete is never called, and freed bytes do not increase. Explicit permanent deletion policy must be separately named and tested.

### P1 — Tauri migration record must commit before source deletion

At baseline, src-tauri/src/advanced.rs can ignore move-record write failure, then delete the source. Source cleanup failure can emit partial followed by done/Ok, which the UI may show as success. Isolated assertions: record-write failure leaves source intact and returns failure; source-remove failure leaves both copies, returns non-success, emits no done terminal event, and retains a usable recovery record.

### P1 — Tauri offline-target Undo must preserve recovery state

At baseline, Undo can treat a missing target as success, rewrite the registry, and clear the move record. A temporarily unavailable volume is not proof that the data is gone. Isolated assertions: offline target returns failure; registry adapter is not called; move-record bytes are unchanged. Legacy records missing originalPath must be rejected without guessing a path or clearing/rewriting the record.

These Tauri findings target the GitHub Release build. A3 owns the fixes in its own worktree; this worktree contains no Tauri production changes. The current A3 diff is under independent review and has not yet been validated here.

### P1 — Native known-folder rollback needs an isolated test

Separate from Tauri: native/src/move_engine2/mod.rs changes a known-folder pointer before removing the source. If source removal fails, the function returns Ok with a link_created journal entry and no done. The transaction UI still enables rollback, but generic rollback does not restore the known-folder pointer. Use an injected filesystem and known-folder adapter with a TempDir source, destination, journal, and config root. Expected assertions: failure does not resolve success or write done; journal remains recoverable; pointer returns to snap.source, or rollback itself reports failure and preserves journal/data. Never change the real Windows known-folder registry for a test.

### P1 — Slint frame-time is unmeasured

Native cleanup progress is polled by the UI every 100 ms (native/src/main.rs start_pump); move2 is polled every 300 ms (move2_async). Work runs on background threads. The home motion preview advances every 66 ms. These are update cadences, not frame-time. No p50/p95/p99 frame interval or hitch count was measured.

### P2 — Slint scan feedback is uneven

Disk scan reports progress by cleanup option. Installed-software scan and single-folder checking wait for the background result before filling the UI model; they show a spinner/hint without scan percentage or heartbeat. Measure feedback delay separately from UI responsiveness.

### P2 — Tauri software-move render cost is a hypothesis

In the React/Tauri path, the backend emits software-move-progress for each copied file. The panel updates state on each event, including repeated integer percentages, and renders non-virtualized lists. This may create IPC and render pressure with many small files; no profile has established a frame-budget violation. Record event count, repeated-percent state updates, React render/commit cost, rAF gap p95, and tasks over 50 ms on a disposable fixture. This observation does not describe the native Slint move2 path.

## Safe fault-injection matrix for A3

Use tests over TempDir-backed data and injected closures/adapters. Do not call shell recycle APIs, touch real AppData, alter real registry keys, or use real user folders/volumes.

| Scenario | Injected condition | Required assertion |
| --- | --- | --- |
| Recycle disabled | Policy false; count permanent-delete closure calls | Match the product policy explicitly. Under fail-closed safety, return Err and keep the fixture. If explicit permanent deletion is supported, require a separate explicit choice. |
| Recycle send fails | Policy true; send_to_bin returns PermissionDenied | Err; original data still exists; permanent-delete closure not called. |
| Freed accounting | Delete helper returns injected error | Failed item adds zero freed bytes and remains. For mixed success/failure, report successful bytes and return a partial/error result. |
| Move-record write fails | Record writer returns PermissionDenied | Source remains; no success terminal event; previous record bytes remain unchanged. |
| Source cleanup fails | Copy/verify succeeds; injected source removal returns PermissionDenied | Both copies remain; result non-success; no done event; recovery record remains. |
| Target volume offline | Inject volume availability false | Undo returns error; registry adapter not called; persistent record bytes unchanged; data paths untouched. |
| Legacy record lacks originalPath | Parse a fixture record with missing field, with both empty and explicit input originalPath | Reject safely; do not guess; do not clear or rewrite the original record bytes. |

After A3 exposes isolated tests, focused commands can run one at a time:

    cargo test --manifest-path src-tauri/Cargo.toml recycle -- --test-threads=1
    cargo test --manifest-path src-tauri/Cargo.toml analysis -- --test-threads=1
    cargo test --manifest-path src-tauri/Cargo.toml advanced -- --test-threads=1

These are proposed commands, not results from this audit.

## Slint WPR / PresentMon plan

1. Build the native release artifact, run the isolated --home-preview --preview-motion mode for 12 seconds, and capture the Dustless process in WPR/WPA or PresentMon. Record p50/p95/p99 frame interval, intervals above 50 ms, CPU, and whether motion is active. The preview has no cleaning/navigation callbacks.
2. For progress pressure, use a disposable test-volume fixture and capture frame intervals while the 100 ms cleanup pump runs; separately capture move2 while the 300 ms pump runs. Keep UI frame metrics separate from backend throughput.
3. Run Disk refresh and installed-software scan for at least five cold/warm rounds. Measure click-to-first-visible-result and click-to-complete as well as frame intervals.
4. Do not use actual user caches or installation directories as stress fixtures. Do not treat the preview or a backend-only benchmark as proof of production UI frame performance.

No WPR/PresentMon run was made; frame-time remains unmeasured.

## Existing NDJSON helper and observed sample

scripts/analyze-progress-log.ps1 reports progress-event cadence and fraction regressions only. It cannot measure frame time or prove that progress was rendered. Reproduce with:

    pwsh -NoProfile -File scripts/analyze-progress-log.ps1 -Path native/testlogs/product-progress-2026-12-14.ndjson

On this baseline sample it reported 235 progress events, 234 intervals, median 251 ms, p95 259 ms, max 345 ms, no fraction regressions, and final frac 0. The corresponding handoff identifies this as a 6,000-item run with zero successful items due to system error 124, so it is not a throughput or UI evidence sample.
