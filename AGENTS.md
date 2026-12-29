# Kokis Mobile project instructions

Read `docs/BUGFIX_NOTES.md` and `docs/MOBILE_PORT_PLAN.md` before changing code. They record root causes, architecture invariants, fixes, and standing workflow rules.

For every rewrite, bugfix, performance improvement, or new feature:

1. **Scope & safety invariants**:
   - Keep `web/style.css` free of hardcoded hex or `rgb()`/`rgba()` colors outside `--md-*` custom properties and use `var(--md-sys-shape-corner-*)` exclusively for `border-radius`.
   - Keep `web/liquid-glass.css` strictly scoped under `html[data-design="liquid-glass"]` (including inside `@media` blocks).
   - Zero inline `<style>`, `<script>`, `style="..."`, or `on*="..."` in HTML; zero `innerHTML`/`outerHTML`/`insertAdjacentHTML`/`document.write` in `web/*.js`.
   - Never log or expose cookies or signed `googlevideo.com` stream URLs across JS IPC.
2. **Cross-platform Rust checks**:
   - Mobile-decoupled audio crate (no `libmpv` / `libloading`):
     - `cargo check -p kyuutube-audio-spike --no-default-features`
     - `cargo test -p kyuutube-audio-spike --no-default-features`
     - `cargo clippy -p kyuutube-audio-spike --no-default-features --lib --tests -- -D warnings`
   - Full workspace (with desktop `libmpv` runtime and null audio output):
     - `KYUUTUBE_MPV_LIBRARY=/path/to/libmpv KYUUTUBE_NULL_OUTPUT=1 cargo test --workspace`
     - `cargo clippy --workspace --all-targets -- -D warnings`
   - Multi-ABI Android NDK check + Clippy (`aarch64-linux-android`, `x86_64-linux-android`, `armv7-linux-androideabi`):
     - `bash tools/check_android_rust.sh`
3. **Frontend & packaging checks**:
   - `node --test tests/*.test.mjs`
   - `python3 -m unittest discover -s tests -p "test_*.py"` (covers `test_release_provisioning.py`, `test_mobile_packaging.py`, and `test_mobile_release.py`)
4. **Performance benchmarks & release verification**:
   - Run `node tools/bench_frontend.mjs` and `node tools/bench_mobile.mjs --check-budgets` for frontend/mobile hot-path and CSS GPU/battery budget verification, and record significant before/after metrics in `PERFORMANCE.md`.
   - Before tagging or publishing mobile builds, follow [`docs/RELEASE_CHECKLIST.md`](docs/RELEASE_CHECKLIST.md).
5. **Cleanup**:
   - Remove temporary scripts, `__pycache__`, and stale build artifacts before finishing.
6. **Change log**:
   - Append a detailed change note for the task in `docs/BUGFIX_NOTES.md` and include a concise summary at the end of the reply.
