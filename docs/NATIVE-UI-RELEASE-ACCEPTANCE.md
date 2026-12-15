# Native UI release acceptance (2 minutes)

Baseline: candidate source commit **fe7fe6ae4f0c3ea0bb27c0b4d49452371bb8c413**. This checklist targets the local release artifact **Dustless.exe (Rust + Slint)**. It does not cover the frozen Tauri/React line.

Run this after A0 has produced the candidate artifact. Use the exact executable and the full A0-approved source SHA; do not substitute an older copy.

## 0:00 — fail-closed provenance gate

From the exact clean source checkout used for the release, record:

    git rev-parse HEAD
    git status --porcelain=v1 --untracked-files=normal

Require HEAD to equal the approved full 40-character SHA and require an empty status. Then validate the executable and adjacent .build.json:

    pwsh -NoProfile -File scripts/test-native-ui-readiness.ps1 -Exe <absolute-Dustless.exe-path> -ExpectedSourceCommit <approved-full-SHA>

Proceed only when the JSON says READY_FOR_MANUAL_GUI_REVIEW, exit code is 0, source_commit equals the approved SHA, source_dirty is false, and source_identity_scope is before_build. The script checks that the recorded absolute artifact path matches, byte count matches, and the executable SHA256 matches artifact_sha256. The build record describes the source snapshot before build; its matching executable hash checks artifact bytes against the sidecar, and is not a cryptographic proof that those source bytes produced the executable. Any missing/malformed sidecar, dirty source, SHA/path/size/hash mismatch, or failed readiness check is **NOT READY: stop and block release**. Do not use -AllowDirtySource for release sign-off.

## 0:20 — two-minute interactive smoke

Use the candidate executable in its read-only preview modes. These render and expose interactive preview controls with fixtures; they do not scan or mutate user data. Check each live window with mouse and keyboard; record pass/fail and any clipping or confusing status.

Open these interactive previews from the candidate directory without --preview-capture, so each window stays open for manual input:

    .\Dustless.exe --home-preview --preview-mode 0 --preview-width 960 --preview-height 620
    .\Dustless.exe --rules-preview --preview-width 960 --preview-height 620
    .\Dustless.exe --disk-preview --preview-busy --preview-width 960 --preview-height 620

1. **Overview, 25 seconds.** Inspect all three Taiji modes (甲/乙/丙) and the accompanying poem/text. Switch modes with the mouse, then use Tab/Shift+Tab to reach a mode and Space/Enter to select it. Confirm the focused item is visible and the selected mode is clear.
2. **Small window, 20 seconds.** Resize to the supported minimum, 960 × 620 logical pixels, then back to about 1200 × 800. Confirm navigation, page title, primary action, and bottom content remain readable and reachable; the window should enforce its declared minimum.
3. **Controls and routes, 25 seconds.** Tab through the side navigation and visible buttons. Check rounded controls in idle, hover, pressed, disabled, and keyboard-focus states where available. Open 应用与自定义 and inspect the sample rules list: search, expand/collapse, selection and risk/status labels. No clean confirmation.
4. **Disk busy state, 20 seconds.** Open the disk busy preview above and inspect only its visual busy/control affordance: progress/status text legibility, disabled styling, and whether the destructive action looks pending rather than complete. The preview dispatches before production callbacks, so it does not test duplicate-operation prevention; that remains **NOT_OBSERVED**.
5. **Wrap up, 10 seconds.** Close the app. Note the candidate SHA, build-record path, readiness result, observed pages, and any fail. Do not infer behavior for screens or states that were not opened.

Optional read-only renderer captures for layout review (use new, nonexistent BMP paths; the app refuses overwrite):

    Dustless.exe --home-preview --preview-mode 0 --preview-width 960 --preview-height 620 --preview-capture .\review-home.bmp
    Dustless.exe --home-preview --preview-mode 1 --preview-width 960 --preview-height 620
    Dustless.exe --home-preview --preview-mode 2 --preview-width 960 --preview-height 620
    Dustless.exe --rules-preview --preview-width 960 --preview-height 620 --preview-capture .\review-rules.bmp
    Dustless.exe --disk-preview --preview-busy --preview-width 960 --preview-height 620 --preview-capture .\review-disk-busy.bmp

The generated BMPs are **read-only preview-fixture captures from the Slint renderer**, not screenshots of a person exercising the live UI. Home/rules/disk fixture values are examples. They can support visual layout review for the exact candidate executable, but do not prove keyboard behavior, production scan/cleanup state, recovery, or frame performance. Keep BMP evidence separate from notes or screenshots of the manually operated candidate.

## Release decision and evidence limits

Block release sign-off if provenance is not ready, any required page/control is clipped or unreachable at minimum size, focus is not visible, or the app displays success for an operation that has not completed. Record unobserved checks as failures to establish, not passes. A busy-state preview only checks visual affordance; duplicate-operation prevention requires a genuine in-progress session and stays unobserved here.

The following remain **NOT_OBSERVED** by this checklist and its previews:

- Real operation failure and recovery/rollback behavior.
- Recycle-bin behavior or execution of any cleanup/deletion.
- Performance benchmark, measured frame intervals, hitch rate, or frame rate.
- Duplicate-operation prevention during a genuine production busy session.

Do not run a real clean, delete, recycle, migration, or rollback as part of this two-minute UI pass. Preview fixture output and the provenance helper are not substitutes for the separately approved safety/recovery and performance evidence required by the release owner.

## Static references

- scripts/test-native-ui-readiness.ps1: artifact/sidecar checks and suggested preview arguments; it does not launch the GUI.
- scripts/write-native-artifact.ps1: adjacent .build.json schema and source snapshot fields.
- native/src/design_preview.rs: read-only UI fixtures, size clamp, and renderer BMP capture.
- native/ui/home.slint, native/ui/shell.slint, native/ui/disk.slint, native/ui/zidu.slint: Taiji modes, navigation/focus, minimum window size, disk state, and rules UI.

