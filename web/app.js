try {
  const t = localStorage.getItem('kyuutube.theme');
  const c = localStorage.getItem('kyuutube.contrast');
  const p = localStorage.getItem('kyuutube.palette');
  if (t) document.documentElement.dataset.theme = t;
  if (c) document.documentElement.dataset.contrast = c;
  if (p) document.documentElement.dataset.palette = p;
  const prefsRaw = localStorage.getItem('kyuutube.prefs');
  if (prefsRaw) {
    const prefs = JSON.parse(prefsRaw);
    if (prefs && typeof prefs === 'object') {
      if (prefs.corner_roundness) document.documentElement.dataset.roundness = prefs.corner_roundness;
      if (prefs.accent_hue !== null && prefs.accent_hue !== undefined) {
        document.documentElement.dataset.customAccent = 'true';
        document.documentElement.style?.setProperty?.('--kyuu-accent-hue', String(prefs.accent_hue));
      }
    }
  }
} catch (_) { /* Appearance cache optional. */ }

const invoke = window.__TAURI__.core.invoke;
const $ = (id) => document.getElementById(id);
let timer = null;
let paused = false;
let active = false;
let refreshInFlight = false;
const time = (seconds) => `${Math.floor(seconds / 60)}:${String(Math.floor(seconds % 60)).padStart(2, '0')}`;

function syncSliderPct(el) {
  if (!el || !el.style?.setProperty) return;
  const min = Number(el.min);
  const max = Number(el.max);
  const lo = Number.isFinite(min) ? min : 0;
  const hi = Number.isFinite(max) && max > lo ? max : 100;
  const val = Number(el.value);
  const safeVal = Number.isFinite(val) ? val : lo;
  const pct = Math.max(0, Math.min(100, ((safeVal - lo) / (hi - lo)) * 100));
  const pctStr = `${pct.toFixed(1)}%`;
  el.style.setProperty('--slider-pct', pctStr);
  el.style.setProperty('--vol-pct', pctStr);
}

async function refresh() {
  if (!active || document.hidden || refreshInFlight) return;
  refreshInFlight = true;
  try {
    const state = await invoke('snapshot');
    paused = state.paused;
    $('pause').textContent = paused ? 'Resume' : 'Pause';
    $('elapsed').textContent = time(state.position_seconds || 0);
    $('seek').max = state.duration_seconds || 1;
    $('seek').value = state.position_seconds || 0;
    syncSliderPct($('seek'));
    $('state').textContent = `${paused ? 'Paused' : 'Local playback'} · ${state.audio_output}`;
  } catch (error) { $('state').textContent = String(error); }
  finally { refreshInFlight = false; }
}

function polling() {
  if (timer !== null) clearInterval(timer);
  timer = null;
  if (active && !document.hidden) { refresh(); timer = setInterval(refresh, 1000); }
}

async function command(name, args) {
  try { await invoke(name, args); return true; }
  catch (error) { $('state').textContent = String(error); return false; }
}
$('play').onclick = async () => {
  $('play').disabled = true;
  try {
    if (await command('play_sample')) {
      active = true;
      for (const id of ['pause', 'seek', 'volume']) $(id).disabled = false;
      await command('volume', { value: Number($('volume').value) });
      polling();
    }
  } finally { $('play').disabled = false; }
};
$('pause').onclick = async () => { if (await command('pause', { paused: !paused })) await refresh(); };
$('seek').oninput = () => { syncSliderPct($('seek')); $('elapsed').textContent = time(Number($('seek').value) || 0); };
$('seek').onchange = async () => { syncSliderPct($('seek')); await command('seek', { seconds: Number($('seek').value) }); await refresh(); };
syncSliderPct($('seek'));
syncSliderPct($('volume'));
$('volume').oninput = () => syncSliderPct($('volume'));
$('volume').onchange = () => { syncSliderPct($('volume')); command('volume', { value: Number($('volume').value) }); };
document.addEventListener('visibilitychange', polling);
window.addEventListener('pagehide', () => { if (timer !== null) clearInterval(timer); timer = null; });

function updateMaximizeIcon(maximized) {
  const isMax = Boolean(maximized);
  const maxIcon = $('win-icon-max');
  const restoreIcon = $('win-icon-restore');
  const maxBtn = $('win-maximize');
  if (maxIcon) maxIcon.hidden = isMax;
  if (restoreIcon) restoreIcon.hidden = !isMax;
  if (maxBtn) {
    maxBtn.setAttribute('aria-pressed', String(isMax));
    maxBtn.setAttribute('aria-label', isMax ? 'Restore window' : 'Maximize window');
  }
}

function getTauriWindow() {
  return window.__TAURI__?.window?.getCurrentWindow?.() || null;
}

async function toggleMaximize() {
  try {
    const next = await invoke('window_toggle_maximize');
    updateMaximizeIcon(next);
  } catch (_) {
    try {
      const w = getTauriWindow();
      if (w && typeof w.toggleMaximize === 'function') {
        await w.toggleMaximize();
        if (typeof w.isMaximized === 'function') {
          updateMaximizeIcon(await w.isMaximized());
        }
      }
    } catch (_fallbackErr) { /* Ignore when window control is unavailable. */ }
  }
}

const titlebarControls = document.querySelector?.('.titlebar-controls');
if (titlebarControls && typeof titlebarControls.addEventListener === 'function') {
  titlebarControls.addEventListener('mousedown', (event) => {
    event?.stopPropagation?.();
  });
}

const minBtn = $('win-minimize');
if (minBtn) {
  minBtn.onclick = () => invoke('window_minimize').catch(() => {
    getTauriWindow()?.minimize?.().catch?.(() => {});
  });
}
const maxBtn = $('win-maximize');
if (maxBtn) maxBtn.onclick = toggleMaximize;
const closeBtn = $('win-close');
if (closeBtn) {
  closeBtn.onclick = () => invoke('window_close').catch(() => {
    getTauriWindow()?.close?.().catch?.(() => {});
  });
}
const titlebar = $('app-titlebar');
if (titlebar) {
  titlebar.ondblclick = (event) => {
    const target = event && event.target;
    if (target && (target.tagName === 'BUTTON' || (typeof target.closest === 'function' && target.closest('.titlebar-controls')))) {
      return;
    }
    toggleMaximize();
  };
}
invoke('window_is_maximized').then(updateMaximizeIcon).catch(() => {});
