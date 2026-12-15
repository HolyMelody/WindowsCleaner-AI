# Dustless realtime and recovery audit

Baseline: commit 6a1bbf46. This report combines static review, isolated log analysis, and proposed fault-injection cases. It contains no real-user-path deletion results and no measured UI frame-time results.

## Rolling integration status — 2026-12-15

This section records later implementation; the findings below describe the baseline.

| Owner | Exclusive scope | Upstream / assumption | Delivered or next minimal result | Stop condition |
| --- | --- | --- | --- | --- |
| A0 coordinator | Main worktree; native build scripts and integration | Frozen executor commits; one heavy validation slot | UI `6da29bb`, build identity `dda879e` + mutex `9f76448`, Tauri safety `12d630e` + `d45407a`, native recovery `dca7fe0` integrated | Candidate tests and Release artifact with matching build record, then read-only UI acceptance |
| A1 | UI worktree, `native/ui/*.slint`; read-only A2 review | Exact final native artifact needed for GUI | UI compile check passed; frozen native patch static review found no new safety blocker | Runtime UI check after artifact is supplied; no extra build |
| A2 | I/O worktree, `move_engine2/{mod,journal,known_txn}.rs` | Known-folder operations tested through injected adapters | Frozen `3bd8341`; first two tests passed; final four-test suite includes missing-entry/type/empty-directory and pointer-failure cases | Final combined targeted test; no claim of throughput improvement |
| A3 / A0 takeover | Scan worktree production changes copied into A0; Tauri `advanced`, `analysis`, `recycle` | Full Tauri offline build cannot resolve `tauri`; A3 session failed after first commit | Fail-closed recycling, correct success accounting, durable move record, offline/third-path Undo refusal, process mutex and Shell path conversion | Helper validation and static command-call ordering; do not present it as native or Tauri end-to-end acceptance |
| A4 | Audit worktree; isolated verification script only | Production helpers and original tests; no real registry/bin calls | Independent static review complete; reusable helper harness being prepared | Report precise test scope and output; do not re-audit unchanged code |

Native validation command: `CARGO_BUILD_JOBS=1`, then `pwsh -NoProfile -File scripts/native-dev.ps1 -Action test -Filter known_txn::tests::`. The first two earlier tests completed on December 15 at 19:10:11 (UTC+08:00): 2 passed, 0 failed; build 24m16s, runtime 3.74s. The final four-test candidate has not yet been run.

Delivered production changes are committed locally and integrated incrementally. Heavy builds/tests are serialized; read-only reviews and independent script preparation continue in parallel. GitHub uploads are paused. The existing Gitee remote was verified; this status does not claim a remote push.

Remaining acceptance gaps: final native test/build, actual UI runtime check, real Shell recoverability, measured UI frame intervals, and credible before/after throughput comparisons. Known-folder external-write races and journal-write failures after successful source removal remain conservative recovery limitations; data preservation is not a proof of automatic recovery.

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
