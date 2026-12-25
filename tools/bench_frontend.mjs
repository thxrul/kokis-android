// Frontend microbenchmarks for kYuutube shell.js hot paths.
// Run: node tools/bench_frontend.mjs [--json]
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const indexHtml = readFileSync(new URL('../web/index.html', import.meta.url), 'utf8');
const musicSrc = readFileSync(new URL('../web/music.js', import.meta.url), 'utf8');
const shellSrc = readFileSync(new URL('../web/shell.js', import.meta.url), 'utf8');
const uiCommonSrc = readFileSync(new URL('../web/ui-common.js', import.meta.url), 'utf8');

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const camelDataKey = (raw) => raw.replace(/-([a-z])/g, (_, ch) => ch.toUpperCase());

function createElement(tag = 'div', attrs = {}) {
  const attributes = new Map();
  const dataset = {};
  const styleProps = new Map();
  for (const [k, v] of Object.entries(attrs)) {
    attributes.set(k, v);
    if (k.startsWith('data-')) dataset[camelDataKey(k.slice(5))] = v;
  }
  const elListeners = new Map();
  const el = {
    tagName: tag.toUpperCase(),
    id: attrs.id || '',
    className: attrs.class || '',
    type: attrs.type || '',
    hidden: Object.prototype.hasOwnProperty.call(attrs, 'hidden'),
    disabled: Object.prototype.hasOwnProperty.call(attrs, 'disabled'),
    checked: Object.prototype.hasOwnProperty.call(attrs, 'checked'),
    inert: Object.prototype.hasOwnProperty.call(attrs, 'inert'),
    value: attrs.value ?? '',
    max: attrs.max ?? '',
    min: attrs.min ?? '',
    textContent: '',
    children: [],
    dataset,
    classList: {
      add(name) {
        const parts = String(el.className || '').split(/\s+/).filter(Boolean);
        if (!parts.includes(name)) parts.push(name);
        el.className = parts.join(' ');
      },
      remove(name) {
        const parts = String(el.className || '').split(/\s+/).filter(Boolean).filter((p) => p !== name);
        el.className = parts.join(' ');
      },
      contains(name) {
        return String(el.className || '').split(/\s+/).filter(Boolean).includes(name);
      },
      toggle(name, force) {
        const has = this.contains(name);
        const next = typeof force === 'boolean' ? force : !has;
        if (next) this.add(name);
        else this.remove(name);
        return next;
      },
    },
    addEventListener(name, fn) {
      if (!elListeners.has(name)) elListeners.set(name, []);
      elListeners.get(name).push(fn);
    },
    dispatchEvent(evt) {
      for (const fn of elListeners.get(evt.type) || []) fn(evt);
    },
    style: {
      setProperty(name, val) { styleProps.set(name, String(val)); },
      removeProperty(name) { styleProps.delete(name); },
      getPropertyValue(name) { return styleProps.get(name) || ''; },
    },
    open: false,
    focused: false,
    parentNode: null,
    scrollCalls: [],
    scrollIntoView(opts) { this.scrollCalls.push(opts); },
    setAttribute(name, val) {
      attributes.set(name, String(val));
      if (name.startsWith('data-')) dataset[camelDataKey(name.slice(5))] = String(val);
    },
    getAttribute(name) { return attributes.has(name) ? attributes.get(name) : null; },
    removeAttribute(name) { attributes.delete(name); },
    append(...items) {
      for (const item of items) {
        if (item && item.tagName === 'FRAGMENT') {
          for (const child of item.children) {
            if (child && child.parentNode && child.parentNode !== this && Array.isArray(child.parentNode.children)) {
              child.parentNode.children = child.parentNode.children.filter((c) => c !== child);
            }
            if (child && typeof child === 'object') child.parentNode = this;
            this.children.push(child);
          }
        } else {
          if (item && item.parentNode && item.parentNode !== this && Array.isArray(item.parentNode.children)) {
            item.parentNode.children = item.parentNode.children.filter((c) => c !== item);
          }
          if (item && typeof item === 'object') item.parentNode = this;
          this.children.push(item);
        }
      }
    },
    replaceChildren(...items) {
      for (const old of this.children) {
        if (old && typeof old === 'object' && old.parentNode === this) old.parentNode = null;
      }
      this.children = [];
      this.append(...items);
    },
    show() { this.open = true; },
    showModal() { this.open = true; },
    close() { this.open = false; },
    focus() { this.focused = true; },
  };
  return el;
}

function parseHtmlTree(html) {
  const byId = new Map();
  const root = createElement('root');
  const stack = [root];
  const voidTags = new Set(['meta', 'link', 'input', 'br', 'hr', 'img', 'path', 'circle', 'source']);
  const tagRe = /<\/?([a-zA-Z0-9-]+)([^>]*)>/g;
  let match;
  while ((match = tagRe.exec(html)) !== null) {
    const full = match[0];
    const tag = match[1].toLowerCase();
    const attrStr = match[2];
    if (full.startsWith('</')) {
      while (stack.length > 1 && stack[stack.length - 1].tagName !== tag.toUpperCase()) stack.pop();
      if (stack.length > 1) stack.pop();
      continue;
    }
    const attrs = {};
    const attrRe = /([a-zA-Z0-9-]+)(?:="([^"]*)")?/g;
    let a;
    while ((a = attrRe.exec(attrStr)) !== null) {
      if (a[1] === '/') continue;
      attrs[a[1]] = a[2] !== undefined ? a[2] : '';
    }
    const node = createElement(tag, attrs);
    if (node.id) byId.set(node.id, node);
    stack[stack.length - 1].children.push(node);
    if (!voidTags.has(tag) && !full.endsWith('/>')) stack.push(node);
  }
  return { byId, root };
}

function createHarness(responses = {}) {
  const { byId } = parseHtmlTree(indexHtml);
  if (byId.has('track-volume')) byId.get('track-volume').value = '70';
  if (byId.has('audio-quality')) byId.get('audio-quality').value = 'high';
  if (byId.has('fx-eq-preset')) byId.get('fx-eq-preset').value = 'flat';
  if (byId.has('fx-tempo')) byId.get('fx-tempo').value = '1';
  if (byId.has('fx-pitch')) byId.get('fx-pitch').value = '1';

  const docListeners = new Map();
  const winListeners = new Map();
  const storage = new Map();
  const body = createElement('body');
  const cssVars = new Map();
  const doc = {
    hidden: false,
    body,
    documentElement: {
      dataset: { accountVerified: 'false', guestMode: 'true', theme: 'dark', contrast: 'standard', palette: 'violet' },
      style: {
        setProperty(name, val) { cssVars.set(name, String(val)); },
        removeProperty(name) { cssVars.delete(name); },
        getPropertyValue(name) { return cssVars.get(name) || ''; },
      },
    },
    getElementById: (id) => byId.get(id) || null,
    createElement: (tag) => createElement(tag),
    createDocumentFragment: () => createElement('fragment'),
    addEventListener(name, fn) {
      if (!docListeners.has(name)) docListeners.set(name, []);
      docListeners.get(name).push(fn);
    },
  };
  const defaults = {
    settings_get: {
      theme: 'dark', contrast: 'standard', palette: 'violet',
      download_quota_mb: 512, resume_queue: true,
      audio_fx: {
        eq_enabled: false, eq_preset: 'flat', eq_bands: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        tempo: 1.0, pitch: 1.0, normalize: false, skip_silence: false, gapless: true, quality: 'high',
      },
    },
    settings_update: ({ settings }) => settings,
    get_audio_fx: () => defaults.settings_get.audio_fx,
    set_audio_fx: ({ fx }) => fx,
    queue_state: { items: [], current_index: null, shuffle: false, repeat: 'off' },
    queue_set_modes: ({ shuffle, repeat }) => ({ items: [], current_index: null, shuffle, repeat }),
    sleep_timer_status: { active: false, remaining_seconds: 0 },
    mpv_runtime_status: { available: true, path: 'libmpv-2.dll', searched_paths: [] },
    downloads_status: { items: [], used_bytes: 0, quota_bytes: 512 * 1024 * 1024, cache_dir: 'cache' },
    local_playlists_list: [],
    history_get: { recent: [], total_plays: 0, total_seconds: 0, top_tracks: [], top_artists: [] },
    snapshot: { paused: false, position_seconds: 12, duration_seconds: 180, muted: false, eof_reached: false },
    window_is_maximized: false,
    get_artwork: null,
    get_animated_artwork: null,
  };
  class FakeCustomEvent {
    constructor(type, init = {}) { this.type = type; this.detail = init.detail; }
  }
  const win = {
    __TAURI__: {
      core: {
        invoke: async (command, args) => {
          const table = { ...defaults, ...responses };
          if (!(command in table)) throw new Error(`Unexpected command ${command}`);
          return typeof table[command] === 'function' ? table[command](args) : table[command];
        },
      },
    },
    addEventListener(name, fn) {
      if (!winListeners.has(name)) winListeners.set(name, []);
      winListeners.get(name).push(fn);
    },
    dispatchEvent(event) {
      for (const fn of winListeners.get(event.type) || []) fn(event);
    },
  };
  const sandbox = {
    document: doc,
    window: win,
    CustomEvent: FakeCustomEvent,
    URL,
    localStorage: {
      getItem: (k) => (storage.has(k) ? storage.get(k) : null),
      setItem: (k, v) => storage.set(k, String(v)),
    },
    setInterval: () => 0,
    clearInterval: () => {},
  };
  const context = vm.createContext(sandbox);
  vm.runInContext(uiCommonSrc, context);
  vm.runInContext(musicSrc, context);
  vm.runInContext(shellSrc, context);
  return { get: (id) => byId.get(id), win, doc, context };
}

function percentile(sorted, p) {
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}

function summarize(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  const median = sorted.length % 2 ? sorted[(sorted.length - 1) / 2] : (sorted[sorted.length / 2 - 1] + sorted[sorted.length / 2]) / 2;
  return {
    median_ms: Math.round(median * 1000) / 1000,
    best_ms: Math.round(sorted[0] * 1000) / 1000,
    p95_ms: Math.round(percentile(sorted, 95) * 1000) / 1000,
  };
}

async function main() {
  const results = {};

  // 1. Accent extraction (2,000 iterations of a 32x32 colorful RGBA image).
  // Evaluated in the host realm so V8 optimizes it like a normal browser global.
  {
    const fnStart = shellSrc.indexOf('function extractAccentFromRgba(');
    let depth = 0;
    let end = fnStart;
    for (let i = shellSrc.indexOf('{', fnStart); i < shellSrc.length; i++) {
      if (shellSrc[i] === '{') depth++;
      else if (shellSrc[i] === '}') {
        depth--;
        if (depth === 0) { end = i + 1; break; }
      }
    }
    const fnSrc = shellSrc.slice(fnStart, end);
    const srgb = new Float64Array(256);
    for (let i = 0; i < 256; i++) {
      const c = i / 255;
      srgb[i] = c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
    }
    const extractHost = new Function('SRGB_TO_LINEAR', 'nearestPaletteForHue', `${fnSrc}; return extractAccentFromRgba;`)(srgb, () => 'violet');
    const rgba = new Uint8ClampedArray(32 * 32 * 4);
    for (let y = 0; y < 32; y++) {
      for (let x = 0; x < 32; x++) {
        const i = (y * 32 + x) * 4;
        rgba[i] = (x * 7 + y * 3 + 40) & 255;
        rgba[i + 1] = (y * 9 + 70) & 255;
        rgba[i + 2] = (x * 5 + y * 2 + 130) & 255;
        rgba[i + 3] = 255;
      }
    }
    extractHost(rgba, 32, 32);
    const t0 = performance.now();
    let sink = 0;
    for (let i = 0; i < 2000; i++) {
      const r = extractHost(rgba, 32, 32);
      sink += r ? r.hue : 0;
    }
    const total = performance.now() - t0;
    results.extract_accent_2000_32x32_ms = Math.round(total * 100) / 100;
    results._accent_sink = sink;
  }

  // 2. Queue list rebuild for 500 tracks (drawer open, every reorder changes order)
  {
    const tracks = Array.from({ length: 500 }, (_, i) => ({
      id: `bench${String(i).padStart(8, '0')}`,
      title: `Benchmark Track ${i}`,
      artist: `Artist ${i % 25}`,
      duration_text: '3:30',
      thumbnail_url: `https://lh3.googleusercontent.com/thumb${i}=w544-h544-l90-rj`,
    }));
    let q = { items: tracks, current_index: 0, shuffle: false, repeat: 'off' };
    const ui = createHarness({
      queue_state: () => q,
      queue_move: ({ from, to }) => {
        const items = q.items.slice();
        const [m] = items.splice(from, 1);
        items.splice(to, 0, m);
        q = { ...q, items };
        return q;
      },
    });
    const shell = ui.win.__KYUUTUBE_SHELL__;
    shell.toggleQueueDrawer(true);
    await tick();
    await tick();
    // Confirm the drawer actually rendered the 500 rows.
    results._queue_rows = ui.get('queue-list').children.length;
    const samples = [];
    for (let i = 0; i < 8; i++) {
      const t0 = performance.now();
      await shell.reorderQueue(i % 2 === 0 ? 0 : 1, i % 2 === 0 ? 1 : 0);
      samples.push(performance.now() - t0);
    }
    results.queue_reorder_render_500 = summarize(samples);
  }

  // 3. Lyrics render for 120 synced lines (100 iterations)
  {
    const ui = createHarness();
    const shell = ui.win.__KYUUTUBE_SHELL__;
    const lines = Array.from({ length: 120 }, (_, i) => ({ start_ms: i * 2000, text: `Line number ${i} with some lyric words` }));
    const payload = { synced: true, source: 'LyricFind', plain: '', lines };
    if (typeof shell.renderLyrics === 'function') {
      const samples = [];
      for (let i = 0; i < 100; i++) {
        const t0 = performance.now();
        shell.renderLyrics(payload);
        samples.push(performance.now() - t0);
      }
      results.lyrics_render_120x100 = summarize(samples);
    } else {
      results.lyrics_render_120x100 = { error: 'renderLyrics not exposed' };
    }
    if (typeof shell.highlightSyncedLyric === 'function') {
      const sweeps = [];
      for (let s = 0; s < 30; s++) {
        shell.renderLyrics(payload);
        const t0 = performance.now();
        for (let i = 0; i < 120; i++) shell.highlightSyncedLyric(i * 2 + 0.1);
        sweeps.push(performance.now() - t0);
      }
      results.lyric_highlight_sweep_120x30 = summarize(sweeps);
    }
  }

  delete results._accent_sink;
  console.log('FRONTEND_BENCH_JSON:' + JSON.stringify(results));
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
