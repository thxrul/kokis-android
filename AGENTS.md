# kYuutube project instructions

Read `docs/BUGFIX_NOTES.md` before changing code. It records root causes, fixes, and the standing workflow rules.

For every rewrite, bugfix, performance improvement, or new feature:

1. Build the release binaries and stage the standalone files in `builds/` (`kyuutube-desktop-spike.exe`, `kyuutube-audio-spike.exe`, `libmpv-2.dll`, `WebView2Loader.dll`, `SHA256SUMS.txt`).
2. Build the Windows installer into `releases/` with `tools/build_installer.ps1` (`kYuutube-<version>-windows-x86_64-setup.exe` plus `SHA256SUMS.txt`).
3. Clean old and unused files every time: remove `target/debug`, `target/tmp`, intermediate `target/release/{deps,build,incremental,.fingerprint,examples}` plus `.rlib`, `.d`, and lock files, while keeping the four runnable release files. Remove temporary scripts and stale build outputs.
4. Run the performance tests: `tools/run_windows_perf.ps1` (release build, process-tree idle measurement, core microbenchmarks) and `node tools/bench_frontend.mjs` (frontend hot paths). Try to improve measured bottlenecks by at least 3x. Repeat optimization rounds until a metric cannot reasonably improve, then record the measured before/after numbers and the concrete reason each remaining metric cannot reach 3x in `PERFORMANCE.md`.
5. Run the checks that cover the change: `node --test tests/*.test.mjs`, `python -m unittest discover -s tests -p test_release_provisioning.py`, `cargo test --locked --workspace`, and `cargo clippy --locked --workspace --all-targets -- -D warnings`. Cargo tests need `KYUUTUBE_MPV_LIBRARY="$(pwd -W)/target/release/libmpv-2.dll"` and `KYUUTUBE_NULL_OUTPUT=1`.
6. Add a detailed change note for the prompt in `docs/BUGFIX_NOTES.md` and at the end of the reply.
