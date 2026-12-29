// Mobile performance & CSS GPU/battery budget profiler for Kokis Mobile.
// Run: node tools/bench_mobile.mjs [--json] [--check-budgets]
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const indexHtml = readFileSync(new URL('../web/index.html', import.meta.url), 'utf8');
const uiCommonSrc = readFileSync(new URL('../web/ui-common.js', import.meta.url), 'utf8');
const musicSrc = readFileSync(new URL('../web/music.js', import.meta.url), 'utf8');
const shellSrc = readFileSync(new URL('../web/shell.js', import.meta.url), 'utf8');
const styleCss = readFileSync(new URL('../web/style.css', import.meta.url), 'utf8');
const liquidGlassCss = readFileSync(new URL('../web/liquid-glass.css', import.meta.url), 'utf8');

const args = new Set(process.argv.slice(2));
const JSON_MODE = args.has('--json');
const CHECK_BUDGETS = args.has('--check-budgets');

const BUDGETS = {
  queue_reorder_500_median_ms: 12.0,
  lyrics_render_120_median_ms: 6.0,
  lyric_highlight_sweep_120x30_median_ms: 6.0,
  per_row_backdrop_filter_violations: 0,
  reduced_transparency_fallback: true,
  reduced_motion_fallback: true,
};

const tick = () => new Promise((resolve) => setTimeout(resolve, 0));
const flushMicrotasks = async (hops = 8) => {
  for (let i = 0; i < hops; i++) await Promise.resolve();
};
const camelDataKey = (raw) => raw.replace(/-([a-z])/g, (_, ch) => ch.toUpperCase());
const round3 = (n) => Math.round(n * 1000) / 1000;
const round2 = (n) => Math.round(n * 100) / 100;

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
    removeAttribute(name) {
      attributes.delete(name);
      if (name.startsWith('data-')) delete dataset[camelDataKey(name.slice(5))];
    },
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

function buildSandbox(responses = {}, platformInfo = { os: 'android', is_mobile: true, default_design: 'material3', audio_backend: 'media3' }) {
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
  const docEl = createElement('html', {
    'data-account-verified': 'false',
    'data-guest-mode': 'true',
    'data-theme': 'dark',
    'data-contrast': 'standard',
    'data-palette': 'violet',
    'data-design': 'material3',
  });
  const doc = {
    hidden: false,
    body,
    documentElement: docEl,
    getElementById: (id) => byId.get(id) || null,
    createElement: (tag) => createElement(tag),
    createDocumentFragment: () => createElement('fragment'),
    addEventListener(name, fn) {
      if (!docListeners.has(name)) docListeners.set(name, []);
      docListeners.get(name).push(fn);
    },
  };

  const defaults = {
    get_platform_info: platformInfo,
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
    mpv_runtime_status: { available: false, path: null, searched_paths: [] },
    downloads_status: { items: [], used_bytes: 0, quota_bytes: 512 * 1024 * 1024, cache_dir: 'cache' },
    local_playlists_list: [],
    history_get: { recent: [], total_plays: 0, total_seconds: 0, top_tracks: [], top_artists: [] },
    snapshot: { paused: false, position_seconds: 12, duration_seconds: 180, muted: false, eof_reached: false },
    window_is_maximized: false,
    get_artwork: null,
    get_animated_artwork: null,
    platform_haptic: null,
    platform_system_appearance: {
      materialYouSeedHex: platformInfo.os === 'android' ? '#6750A4' : null,
      materialYouPrimaryHex: platformInfo.os === 'android' ? '#6750A4' : null,
      materialYouSecondaryHex: null,
      materialYouTertiaryHex: null,
      dynamicTypeScale: 1.0,
      reducedTransparency: false,
      reducedMotion: false,
      nativeGlassAvailable: platformInfo.os === 'ios',
      darkMode: true,
    },
    platform_set_system_bars: null,
    platform_configure_liquid_glass: ({ enabled }) => ({
      applied: Boolean(enabled && platformInfo.os === 'ios'),
      nativeGlassAvailable: platformInfo.os === 'ios',
    }),
    platform_set_can_go_back: null,
    platform_share_track: { shared: false },
    platform_sync_automotive: null,
  };

  class FakeCustomEvent {
    constructor(type, init = {}) { this.type = type; this.detail = init.detail; }
  }

  const win = {
    __TAURI__: {
      core: {
        invoke: async (command, invokeArgs) => {
          const table = { ...defaults, ...responses };
          if (!(command in table)) throw new Error(`Unexpected command ${command}`);
          return typeof table[command] === 'function' ? table[command](invokeArgs) : table[command];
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
      removeItem: (k) => storage.delete(k),
    },
    setInterval: () => 0,
    clearInterval: () => {},
  };

  return { byId, doc, win, sandbox, storage };
}

function createHarness(responses = {}, platformInfo) {
  const env = buildSandbox(responses, platformInfo);
  const context = vm.createContext(env.sandbox);
  vm.runInContext(uiCommonSrc, context);
  vm.runInContext(musicSrc, context);
  vm.runInContext(shellSrc, context);
  return { get: (id) => env.byId.get(id), win: env.win, doc: env.doc, context, storage: env.storage };
}

function percentile(sorted, p) {
  const idx = Math.min(sorted.length - 1, Math.max(0, Math.ceil((p / 100) * sorted.length) - 1));
  return sorted[idx];
}

function summarize(samples) {
  const sorted = [...samples].sort((a, b) => a - b);
  const median = sorted.length % 2
    ? sorted[(sorted.length - 1) / 2]
    : (sorted[sorted.length / 2 - 1] + sorted[sorted.length / 2]) / 2;
  return {
    median_ms: round3(median),
    best_ms: round3(sorted[0]),
    p95_ms: round3(percentile(sorted, 95)),
  };
}

// Minimal recursive CSS rule/media parser (zero dependencies, handles comments and nested @-rules).
function parseCss(css) {
  const clean = css.replace(/\/\*[\s\S]*?\*\//g, '');
  const rules = [];
  const mediaBlocks = [];
  let i = 0;

  function walk(endChar, mediaStack) {
    while (i < clean.length) {
      while (i < clean.length && /\s/.test(clean[i])) i++;
      if (i >= clean.length || clean[i] === endChar) {
        i++;
        return;
      }
      const start = i;
      while (i < clean.length && clean[i] !== '{' && clean[i] !== ';' && clean[i] !== '}') i++;
      if (i >= clean.length || clean[i] === '}') {
        i++;
        return;
      }
      if (clean[i] === ';') {
        i++;
        continue;
      }
      const prelude = clean.slice(start, i).trim();
      i++; // consume '{'

      if (/^@(?:media|supports|layer)\b/i.test(prelude)) {
        const blockStart = i;
        const startRuleIdx = rules.length;
        walk('}', [...mediaStack, prelude]);
        const blockText = clean.slice(blockStart, Math.max(blockStart, i - 1));
        if (/^@media\b/i.test(prelude)) {
          mediaBlocks.push({
            prelude,
            body: blockText,
            rules: rules.slice(startRuleIdx),
          });
        }
      } else if (prelude.startsWith('@')) {
        // @keyframes, @font-face, etc.: skip balanced braces.
        let depth = 1;
        while (i < clean.length && depth > 0) {
          if (clean[i] === '{') depth++;
          else if (clean[i] === '}') depth--;
          i++;
        }
      } else {
        const bodyStart = i;
        let depth = 1;
        while (i < clean.length && depth > 0) {
          if (clean[i] === '{') depth++;
          else if (clean[i] === '}') depth--;
          i++;
        }
        const body = clean.slice(bodyStart, i - 1);
        rules.push({ selector: prelude, body, media: [...mediaStack] });
      }
    }
  }

  walk(null, []);
  return { rules, mediaBlocks };
}

function splitSelectors(selectorList) {
  const parts = [];
  let depth = 0;
  let start = 0;
  for (let idx = 0; idx < selectorList.length; idx++) {
    const ch = selectorList[idx];
    if (ch === '(' || ch === '[') depth++;
    else if (ch === ')' || ch === ']') depth = Math.max(0, depth - 1);
    else if (ch === ',' && depth === 0) {
      parts.push(selectorList.slice(start, idx).trim());
      start = idx + 1;
    }
  }
  const tail = selectorList.slice(start).trim();
  if (tail) parts.push(tail);
  return parts;
}

function extractBackdropFilterDecls(body) {
  const decls = [];
  const re = /(?:^|[;\s])(-webkit-backdrop-filter|backdrop-filter)\s*:\s*([^;]+)/gi;
  let m;
  while ((m = re.exec(body)) !== null) {
    decls.push({ property: m[1].toLowerCase(), value: m[2].trim() });
  }
  return decls;
}

function isScrollingRowSelector(sel) {
  const normalized = sel.replace(/\s+/g, ' ').trim();
  if (/\.track-item\b/.test(normalized)) return true;
  if (/\.track-main-btn\b/.test(normalized)) return true;
  if (/\.track-row\b/.test(normalized)) return true;
  if (/\.track-list\b[^,]*\bli\b/.test(normalized)) return true;
  if (/\.lyrics-list\b[^,]*\bli\b/.test(normalized)) return true;
  return false;
}

function auditCssLayers() {
  const files = [
    { name: 'web/style.css', css: styleCss },
    { name: 'web/liquid-glass.css', css: liquidGlassCss },
  ];

  const perFile = {};
  const violations = [];
  let totalBackdropRules = 0;
  let totalActiveBackdropRules = 0;
  let totalResetBackdropRules = 0;
  let reducedTransparencyFallback = false;
  let reducedMotionFallback = false;

  for (const { name, css } of files) {
    const parsed = parseCss(css);
    let activeRules = 0;
    let resetRules = 0;

    for (const rule of parsed.rules) {
      const decls = extractBackdropFilterDecls(rule.body);
      if (decls.length === 0) continue;
      const activeDecls = decls.filter((d) => !/^(?:none|initial|unset|revert)\b/i.test(d.value));
      if (activeDecls.length > 0) {
        activeRules++;
        for (const sel of splitSelectors(rule.selector)) {
          if (isScrollingRowSelector(sel)) {
            violations.push({
              file: name,
              selector: sel.replace(/\s+/g, ' '),
              property: activeDecls[0].property,
              value: activeDecls[0].value,
            });
          }
        }
      } else {
        resetRules++;
      }
    }

    perFile[name] = {
      total_rules: parsed.rules.length,
      backdrop_filter_rules: activeRules + resetRules,
      active_backdrop_filter_rules: activeRules,
      reset_none_backdrop_filter_rules: resetRules,
    };
    totalBackdropRules += activeRules + resetRules;
    totalActiveBackdropRules += activeRules;
    totalResetBackdropRules += resetRules;

    if (name === 'web/liquid-glass.css') {
      for (const mb of parsed.mediaBlocks) {
        if (/prefers-reduced-transparency\s*:\s*reduce/i.test(mb.prelude)) {
          const disablesBlur = mb.rules.some((r) =>
            /(?:backdrop-filter\s*:\s*none|--lg-blur\s*:\s*none)/i.test(r.body),
          );
          if (disablesBlur) reducedTransparencyFallback = true;
        }
        if (/prefers-reduced-motion\s*:\s*reduce/i.test(mb.prelude)) {
          const reducesMotion = mb.rules.some((r) =>
            /(?:transition-duration|transform\s*:\s*none|animation\s*:\s*none)/i.test(r.body),
          );
          if (reducesMotion) reducedMotionFallback = true;
        }
      }
    }
  }

  return {
    files: perFile,
    total_backdrop_filter_rules: totalBackdropRules,
    active_backdrop_filter_rules: totalActiveBackdropRules,
    reset_none_backdrop_filter_rules: totalResetBackdropRules,
    per_row_backdrop_filter_violations: violations.length,
    violation_details: violations,
    reduced_transparency_fallback: reducedTransparencyFallback,
    reduced_motion_fallback: reducedMotionFallback,
  };
}

async function benchColdShellInit() {
  const iosPlatform = { os: 'ios', is_mobile: true, default_design: 'liquid-glass', audio_backend: 'avplayer' };
  const androidPlatform = { os: 'android', is_mobile: true, default_design: 'material3', audio_backend: 'media3' };

  async function measureOnce(platformInfo, expectedDesign) {
    const env = buildSandbox({}, platformInfo);
    const t0 = performance.now();
    const context = vm.createContext(env.sandbox);
    vm.runInContext(uiCommonSrc, context);
    vm.runInContext(musicSrc, context);
    vm.runInContext(shellSrc, context);
    await flushMicrotasks(12);
    const elapsed = performance.now() - t0;
    const actualOs = env.doc.documentElement.dataset.platform;
    const actualDesign = env.doc.documentElement.dataset.design;
    if (actualOs !== platformInfo.os || actualDesign !== expectedDesign) {
      throw new Error(`Cold init platform mismatch: expected ${platformInfo.os}/${expectedDesign}, got ${actualOs}/${actualDesign}`);
    }
    return elapsed;
  }

  // Warmup once so V8 code caches stabilize similarly across measurements.
  await measureOnce(iosPlatform, 'liquid-glass');
  await measureOnce(androidPlatform, 'material3');

  const iosSamples = [];
  const androidSamples = [];
  for (let i = 0; i < 5; i++) {
    iosSamples.push(await measureOnce(iosPlatform, 'liquid-glass'));
    androidSamples.push(await measureOnce(androidPlatform, 'material3'));
  }

  const iosSummary = summarize(iosSamples);
  const androidSummary = summarize(androidSamples);
  const combinedSummary = summarize([...iosSamples, ...androidSamples]);

  return {
    shell_cold_init_ms: combinedSummary.median_ms,
    shell_cold_init_ios_ms: iosSummary.median_ms,
    shell_cold_init_android_ms: androidSummary.median_ms,
    shell_cold_init_detail: {
      combined: combinedSummary,
      ios_liquid_glass: iosSummary,
      android_material3: androidSummary,
    },
  };
}

async function benchDesignSwitch() {
  const iosPlatform = { os: 'ios', is_mobile: true, default_design: 'liquid-glass', audio_backend: 'avplayer' };
  const ui = createHarness({}, iosPlatform);
  await flushMicrotasks(12);
  const shell = ui.win.__KYUUTUBE_SHELL__;

  // Warmup toggles
  for (let i = 0; i < 10; i++) {
    shell.setDesignPreference(i % 2 === 0 ? 'material3' : 'liquid-glass');
  }

  const t0 = performance.now();
  let lastDesign = '';
  for (let i = 0; i < 100; i++) {
    const target = i % 2 === 0 ? 'material3' : 'liquid-glass';
    const res = shell.setDesignPreference(target);
    lastDesign = res.design;
  }
  const elapsed = performance.now() - t0;

  if (lastDesign !== 'liquid-glass' || ui.doc.documentElement.dataset.design !== 'liquid-glass') {
    throw new Error(`Design switch mismatch: expected liquid-glass, got ${lastDesign}`);
  }

  // Also verify direct applyPlatformDesign transitions between android/material3 and ios/liquid-glass.
  ui.storage.delete('kokis.designOverride');
  const tDirect = performance.now();
  for (let i = 0; i < 100; i++) {
    const res = shell.applyPlatformDesign(
      i % 2 === 0
        ? { os: 'android', is_mobile: true, default_design: 'material3' }
        : { os: 'ios', is_mobile: true, default_design: 'liquid-glass' },
    );
    lastDesign = res.design;
  }
  const directElapsed = performance.now() - tDirect;

  if (lastDesign !== 'liquid-glass') {
    throw new Error(`applyPlatformDesign switch mismatch: expected liquid-glass, got ${lastDesign}`);
  }

  return {
    design_switch_100x_ms: round3(elapsed),
    apply_platform_design_100x_ms: round3(directElapsed),
  };
}

async function benchMobileQueueReorder() {
  const tracks = Array.from({ length: 500 }, (_, i) => ({
    id: `mobq${String(i).padStart(7, '0')}`,
    title: `Mobile Queue Track ${i}`,
    artist: `Artist ${i % 25}`,
    duration_text: '3:30',
    thumbnail_url: `https://lh3.googleusercontent.com/thumb${i}=w544-h544-l90-rj`,
  }));
  let q = { items: tracks, current_index: 0, shuffle: false, repeat: 'off' };
  const ui = createHarness(
    {
      queue_state: () => q,
      queue_move: ({ from, to }) => {
        const items = q.items.slice();
        const [moved] = items.splice(from, 1);
        items.splice(to, 0, moved);
        q = { ...q, items };
        return q;
      },
    },
    { os: 'android', is_mobile: true, default_design: 'material3', audio_backend: 'media3' },
  );
  const shell = ui.win.__KYUUTUBE_SHELL__;
  shell.toggleQueueDrawer(true);
  await tick();
  await tick();

  const queueRows = ui.get('queue-list').children.length;
  if (queueRows !== 500) {
    throw new Error(`Expected 500 queue rows rendered, got ${queueRows}`);
  }

  const samples = [];
  for (let i = 0; i < 10; i++) {
    const t0 = performance.now();
    await shell.reorderQueue(i % 2 === 0 ? 0 : 1, i % 2 === 0 ? 1 : 0);
    samples.push(performance.now() - t0);
  }
  const summary = summarize(samples);
  return {
    queue_rows_verified: queueRows,
    queue_reorder_500_median_ms: summary.median_ms,
    queue_reorder_500_p95_ms: summary.p95_ms,
    queue_reorder_500_best_ms: summary.best_ms,
  };
}

async function benchSyncedLyrics() {
  const ui = createHarness(
    {},
    { os: 'ios', is_mobile: true, default_design: 'liquid-glass', audio_backend: 'avplayer' },
  );
  const shell = ui.win.__KYUUTUBE_SHELL__;
  const lines = Array.from({ length: 120 }, (_, i) => ({
    start_ms: i * 2000,
    text: `Synced mobile lyric line ${i} for smooth frame pacing`,
  }));
  const payload = { synced: true, source: 'LRCLIB', plain: '', lines };

  const renderSamples = [];
  for (let i = 0; i < 100; i++) {
    const t0 = performance.now();
    shell.renderLyrics(payload);
    renderSamples.push(performance.now() - t0);
  }
  const renderSummary = summarize(renderSamples);

  const sweepSamples = [];
  for (let s = 0; s < 30; s++) {
    shell.renderLyrics(payload);
    const t0 = performance.now();
    for (let i = 0; i < 120; i++) {
      shell.highlightSyncedLyric(i * 2 + 0.1);
    }
    sweepSamples.push(performance.now() - t0);
  }
  const sweepSummary = summarize(sweepSamples);

  return {
    lyrics_render_120_median_ms: renderSummary.median_ms,
    lyrics_render_120_p95_ms: renderSummary.p95_ms,
    lyrics_render_120_best_ms: renderSummary.best_ms,
    lyric_highlight_sweep_120x30_median_ms: sweepSummary.median_ms,
    lyric_highlight_sweep_120x30_p95_ms: sweepSummary.p95_ms,
    lyric_highlight_sweep_120x30_best_ms: sweepSummary.best_ms,
  };
}

async function benchGestureAndPredictiveBack() {
  const ui = createHarness(
    {},
    { os: 'android', is_mobile: true, default_design: 'material3', audio_backend: 'media3' },
  );
  await flushMicrotasks(12);
  const shell = ui.win.__KYUUTUBE_SHELL__;

  const sheetPatterns = [
    [0, 120],
    [10, 92],
    [70, 92],
    [0, 40],
    [-12, 140],
  ];
  const miniPatterns = [
    [-90, 8],
    [85, -10],
    [30, 5],
    [-80, 75],
    [110, 12],
  ];

  // Warmup
  for (let i = 0; i < 100; i++) {
    shell.evaluateSheetSwipeDismiss(0, 120);
    shell.evaluateMiniPlayerSwipe(-90, 5);
    shell.computeCanGoBack();
  }

  let sink = 0;
  const t0 = performance.now();
  for (let i = 0; i < 1000; i++) {
    const [sx, sy] = sheetPatterns[i % sheetPatterns.length];
    const [mx, my] = miniPatterns[i % miniPatterns.length];
    if (shell.evaluateSheetSwipeDismiss(sx, sy)) sink++;
    const dir = shell.evaluateMiniPlayerSwipe(mx, my);
    if (dir === 'next') sink += 2;
    else if (dir === 'previous') sink += 3;
    if (shell.computeCanGoBack()) sink += 5;
  }
  const elapsed = performance.now() - t0;

  if (sink === 0) {
    throw new Error('Gesture/back benchmark sink unexpectedly zero');
  }

  return {
    gesture_and_back_1000x_ms: round3(elapsed),
    gesture_and_back_per_eval_us: round2((elapsed * 1000) / 3000),
  };
}

function evaluateBudgets(metrics, cssAudit) {
  const checks = {
    queue_reorder_500_median_ms: {
      limit: `< ${BUDGETS.queue_reorder_500_median_ms} ms`,
      actual: metrics.queue_reorder_500_median_ms,
      passed: metrics.queue_reorder_500_median_ms < BUDGETS.queue_reorder_500_median_ms,
    },
    lyrics_render_120_median_ms: {
      limit: `< ${BUDGETS.lyrics_render_120_median_ms} ms`,
      actual: metrics.lyrics_render_120_median_ms,
      passed: metrics.lyrics_render_120_median_ms < BUDGETS.lyrics_render_120_median_ms,
    },
    lyric_highlight_sweep_120x30_median_ms: {
      limit: `< ${BUDGETS.lyric_highlight_sweep_120x30_median_ms} ms`,
      actual: metrics.lyric_highlight_sweep_120x30_median_ms,
      passed: metrics.lyric_highlight_sweep_120x30_median_ms < BUDGETS.lyric_highlight_sweep_120x30_median_ms,
    },
    per_row_backdrop_filter_violations: {
      limit: `=== ${BUDGETS.per_row_backdrop_filter_violations}`,
      actual: cssAudit.per_row_backdrop_filter_violations,
      passed: cssAudit.per_row_backdrop_filter_violations === BUDGETS.per_row_backdrop_filter_violations,
    },
    reduced_transparency_fallback: {
      limit: '=== true',
      actual: cssAudit.reduced_transparency_fallback,
      passed: cssAudit.reduced_transparency_fallback === true,
    },
    reduced_motion_fallback: {
      limit: '=== true',
      actual: cssAudit.reduced_motion_fallback,
      passed: cssAudit.reduced_motion_fallback === true,
    },
  };

  const failures = Object.entries(checks)
    .filter(([, c]) => !c.passed)
    .map(([name, c]) => `${name}: actual=${c.actual}, expected ${c.limit}`);

  return {
    budgets_passed: failures.length === 0,
    budget_checks: checks,
    budget_failures: failures,
  };
}

async function main() {
  const coldInit = await benchColdShellInit();
  const designSwitch = await benchDesignSwitch();
  const queueReorder = await benchMobileQueueReorder();
  const lyrics = await benchSyncedLyrics();
  const gestureBack = await benchGestureAndPredictiveBack();
  const cssAudit = auditCssLayers();

  const metrics = {
    ...coldInit,
    ...designSwitch,
    ...queueReorder,
    ...lyrics,
    ...gestureBack,
  };

  const budgetResult = evaluateBudgets(metrics, cssAudit);

  const report = {
    node_version: process.version,
    platform: `${process.platform}-${process.arch}`,
    ...metrics,
    css_audit: cssAudit,
    per_row_backdrop_filter_violations: cssAudit.per_row_backdrop_filter_violations,
    reduced_transparency_fallback: cssAudit.reduced_transparency_fallback,
    reduced_motion_fallback: cssAudit.reduced_motion_fallback,
    ...budgetResult,
  };

  if (JSON_MODE) {
    console.log(JSON.stringify(report, null, 2));
  } else {
    console.log('=== Kokis Mobile Performance & CSS Budget Profiler ===');
    console.log(`Cold shell init (median):       ${report.shell_cold_init_ms} ms (iOS: ${report.shell_cold_init_ios_ms} ms, Android: ${report.shell_cold_init_android_ms} ms)`);
    console.log(`Design switch (100x toggles):   ${report.design_switch_100x_ms} ms (applyPlatformDesign 100x: ${report.apply_platform_design_100x_ms} ms)`);
    console.log(`Queue 500-track reorder:        median ${report.queue_reorder_500_median_ms} ms | p95 ${report.queue_reorder_500_p95_ms} ms | best ${report.queue_reorder_500_best_ms} ms (budget < ${BUDGETS.queue_reorder_500_median_ms} ms)`);
    console.log(`Synced lyrics render (120x100): median ${report.lyrics_render_120_median_ms} ms | p95 ${report.lyrics_render_120_p95_ms} ms (budget < ${BUDGETS.lyrics_render_120_median_ms} ms)`);
    console.log(`Lyric highlight sweep (120x30): median ${report.lyric_highlight_sweep_120x30_median_ms} ms | p95 ${report.lyric_highlight_sweep_120x30_p95_ms} ms (budget < ${BUDGETS.lyric_highlight_sweep_120x30_median_ms} ms)`);
    console.log(`Touch gesture + back (1000x):   ${report.gesture_and_back_1000x_ms} ms (${report.gesture_and_back_per_eval_us} us/eval)`);
    console.log(`CSS backdrop-filter audit:      ${cssAudit.active_backdrop_filter_rules} active / ${cssAudit.reset_none_backdrop_filter_rules} none-resets across style.css (${cssAudit.files['web/style.css'].active_backdrop_filter_rules} active) & liquid-glass.css (${cssAudit.files['web/liquid-glass.css'].active_backdrop_filter_rules} active)`);
    console.log(`Per-row backdrop violations:    ${cssAudit.per_row_backdrop_filter_violations} (budget === 0)`);
    console.log(`Liquid Glass a11y fallbacks:    reduced-transparency=${cssAudit.reduced_transparency_fallback}, reduced-motion=${cssAudit.reduced_motion_fallback}`);
    console.log(`Budgets passed:                 ${report.budgets_passed ? 'PASS' : 'FAIL'}`);
    if (report.budget_failures.length > 0) {
      for (const failure of report.budget_failures) {
        console.error(`BUDGET FAILURE: ${failure}`);
      }
    }
    console.log('MOBILE_BENCH_JSON:' + JSON.stringify(report));
  }

  if (CHECK_BUDGETS && !report.budgets_passed) {
    process.exit(1);
  }
}

main().catch((error) => {
  console.error(error);
  process.exit(1);
});
