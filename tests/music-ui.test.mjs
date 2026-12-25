import test from 'node:test';
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';

const uiCommonSrc = readFileSync(new URL('../web/ui-common.js', import.meta.url), 'utf8');

function runUi(source, context) {
  vm.runInNewContext(uiCommonSrc, context);
  vm.runInNewContext(source, context);
}

const source = readFileSync(new URL('../web/music.js', import.meta.url), 'utf8');
const html = readFileSync(new URL('../web/index.html', import.meta.url), 'utf8');
const tick = () => new Promise(setImmediate);
const track = { id: 'abcdefghijk', title: '<Song>', artist: 'Artist' };
function deferred() { let resolve; const promise = new Promise(yes => { resolve = yes; }); return { promise, resolve }; }
function screen(responses = {}) {
  function element(tag = '') {
    return { tag, children: [], textContent: '', hidden: false, disabled: false, value: '',
      append(...items) { this.children.push(...items); },
      replaceChildren(...items) { this.children = items.flatMap(item => item.tag === 'fragment' ? item.children : [item]); },
    };
  }
  const elements = new Map([...html.matchAll(/\bid="([^"]+)"/g)].map(([, id]) => [id, element()]));
  elements.get('track-volume').value = '70';
  const calls = [], events = new Map(), timers = new Map(); let sequence = 0;
  const document = {
    hidden: false, documentElement: { dataset: { accountVerified: 'true' } },
    getElementById: id => elements.get(id), createElement: element,
    createDocumentFragment: () => element('fragment'),
    addEventListener: (name, handler) => events.set(name, handler),
  };
  const defaults = { stop_music: null, volume: null, snapshot: { paused: false, position_seconds: 1, duration_seconds: 30 } };
  const recentStore = new Map();
  const window = {
    localStorage: {
      getItem: (key) => recentStore.get(key) ?? null,
      setItem: (key, value) => recentStore.set(key, String(value)),
    },
    __TAURI__: { core: { invoke: async (command, args) => {
      calls.push({ command, args });
      const table = { ...defaults, ...responses };
      if (!(command in table)) throw new Error(`Unexpected command ${command}`);
      return typeof table[command] === 'function' ? table[command](args) : table[command];
    } } },
    addEventListener: (name, handler) => events.set(name, handler),
  };
  runUi(source, { document, window, setInterval: handler => { const id = ++sequence; timers.set(id, handler); return id; }, clearInterval: id => timers.delete(id) });
  const get = id => elements.get(id);
  const search = async () => { get('music-query').value = 'query'; await get('music-search').onsubmit({ preventDefault() {} }); };
  const select = () => get('music-results').children[0].children[0].onclick();
  return { get, calls, timers, events, document, window, search, select };
}

test('search results are bounded, use literal metadata, and play sends only a track ID', async () => {
  const ui = screen({ search_music: Array(30).fill(track), play_music: track });
  await ui.search();
  assert.equal(ui.get('music-results').children.length, 25);
  assert.equal(ui.get('music-results').children[0].children[0].children[1].children[0].textContent, '<Song>');
  await ui.select();
  const args = ui.calls.find(call => call.command === 'play_music').args;
  assert.deepEqual(Object.keys(args), ['id']); assert.equal(args.id, track.id);
  assert.equal(ui.get('playing-title').textContent, track.title);
  assert.equal(ui.get('play-pause').disabled, false);
});

test('recent searches appear when the query is empty and can run again', async () => {
  const ui = screen({ search_music: [track] });
  await ui.search();
  ui.get('music-query').value = '';
  ui.get('music-query').oninput();
  const wrap = ui.get('recent-searches');
  assert.equal(wrap.hidden, false);
  const chips = ui.get('recent-search-list').children;
  assert.equal(chips[0].textContent, 'query');
  chips[0].onclick();
  await tick();
  assert.equal(ui.get('music-query').value, 'query');
});

test('stopping during startup cannot revive a late playback response (no visible stop button, internal stop_music preserved)', async () => {
  const starting = deferred();
  const ui = screen({ search_music: [track], play_music: () => starting.promise });
  assert.equal(ui.get('stop-music'), undefined, '#stop-music button must not exist in the UI');
  await ui.search(); const playing = ui.select();
  await ui.window.__KYUUTUBE_PLAYER__.stop();
  starting.resolve(track); await playing;
  assert.ok(ui.calls.some(call => call.command === 'stop_music'));
  assert.equal(ui.get('music-player').hidden, true);
  assert.equal(ui.get('play-pause').disabled, true);
  assert.equal(ui.timers.size, 0);
  assert.equal(ui.calls.filter(call => call.command === 'volume').length, 0);
});

test('a search response after sign-out cannot repopulate the library', async () => {
  const searching = deferred();
  const ui = screen({ search_music: () => searching.promise });
  const task = ui.search();
  ui.events.get('kyuutube-account')({ detail: { connected: false } });
  searching.resolve([track]); await task;
  assert.equal(ui.get('music-results').children.length, 0);
  assert.equal(ui.get('music-browser').hidden, true);
});

test('sign-out stops native audio and clears bounded result state', async () => {
  const ui = screen({ search_music: [track], play_music: track });
  await ui.search(); await ui.select();
  ui.events.get('kyuutube-account')({ detail: { connected: false } });
  await tick();
  assert.ok(ui.calls.some(call => call.command === 'stop_music'));
  assert.equal(ui.get('music-results').children.length, 0);
  assert.equal(ui.timers.size, 0);
});

test('hidden windows stop polling and resume a single timer when visible', async () => {
  const ui = screen({ search_music: [track], play_music: track });
  await ui.search(); await ui.select(); await tick();
  assert.equal(ui.timers.size, 1);
  ui.document.hidden = true; ui.events.get('visibilitychange')();
  assert.equal(ui.timers.size, 0);
  ui.document.hidden = false; ui.events.get('visibilitychange')();
  assert.equal(ui.timers.size, 1);
});

test('required advertisements are reported rather than silently treated as playback', async () => {
  const ui = screen({ search_music: [track], play_music: () => { throw new Error('This track requires ads that the native player cannot handle yet'); } });
  await ui.search(); await ui.select();
  assert.match(ui.get('music-status').textContent, /needs ads/);
  assert.equal(ui.get('play-pause').disabled, true);
  assert.equal(ui.timers.size, 0);
});

test('clear search button resets query, results, and status on Home', async () => {
  const ui = screen({ search_music: [track] });
  await ui.search();
  assert.equal(ui.get('search-clear').hidden, false);
  assert.equal(ui.get('music-results').children.length, 1);
  ui.get('search-clear').onclick();
  assert.equal(ui.get('music-query').value, '');
  assert.equal(ui.get('music-results').children.length, 0);
  assert.equal(ui.get('search-clear').hidden, true);
});

test('pausing playback stops snapshot polling and resuming restarts a single timer', async () => {
  let isPaused = false;
  const ui = screen({
    search_music: [track],
    play_music: track,
    pause: ({ paused }) => { isPaused = paused; return null; },
    snapshot: () => ({ paused: isPaused, position_seconds: 5, duration_seconds: 30 }),
  });
  await ui.search(); await ui.select(); await tick();
  assert.equal(ui.timers.size, 1);
  await ui.get('play-pause').onclick(); await tick();
  assert.equal(ui.timers.size, 0);
  assert.equal(ui.get('play-icon').hidden, false);
  assert.equal(ui.get('pause-icon').hidden, true);
  assert.equal(ui.get('play-pause').textContent, '');
  await ui.get('play-pause').onclick(); await tick();
  assert.equal(ui.timers.size, 1);
  assert.equal(ui.get('play-icon').hidden, true);
  assert.equal(ui.get('pause-icon').hidden, false);
});

test('setSvgHidden updates hidden attribute on SVGElement icons and 500ms progressive thumb loader swaps cleanly', async () => {
  // Build a harness with attribute tracking and controllable Image + setTimeout
  const attrs = new Map();
  function element(tag = '') {
    const elAttrs = new Map();
    const classes = new Set();
    const el = {
      tag, tagName: tag.toUpperCase(), children: [], textContent: '', hidden: false, disabled: false, value: '', src: '',
      className: '',
      classList: {
        add(c) { classes.add(c); el.className = [...classes].join(' '); },
        remove(c) { classes.delete(c); el.className = [...classes].join(' '); },
        contains(c) { return classes.has(c); },
      },
      setAttribute(k, v) { elAttrs.set(k, String(v)); },
      getAttribute(k) { return elAttrs.has(k) ? elAttrs.get(k) : null; },
      removeAttribute(k) { elAttrs.delete(k); },
      append(...items) { this.children.push(...items); },
      replaceChildren(...items) { this.children = items.flatMap((item) => item.tag === 'fragment' ? item.children : [item]); },
    };
    return el;
  }
  const elements = new Map([...html.matchAll(/\bid="([^"]+)"/g)].map(([, id]) => [id, element()]));
  elements.get('track-volume').value = '70';
  const timeouts = new Map();
  let tSeq = 0;
  const probes = [];
  class FakeImage {
    constructor() { probes.push(this); }
  }
  const events = new Map();
  const trackHi = {
    id: 'abcdefghijk',
    title: 'Art Song',
    artist: 'Artist',
    thumbnail_url: 'https://lh3.googleusercontent.com/cover=w544-h544-l90-rj',
  };
  const doc = {
    hidden: false,
    documentElement: { dataset: { accountVerified: 'true' } },
    getElementById: (id) => elements.get(id),
    createElement: element,
    createDocumentFragment: () => element('fragment'),
    addEventListener: (name, handler) => events.set(name, handler),
  };
  let isPaused = false;
  let isMuted = false;
  const win = {
    __TAURI__: { core: { invoke: async (cmd, args) => {
      if (cmd === 'search_music') return [trackHi];
      if (cmd === 'play_music') { isPaused = false; return trackHi; }
      if (cmd === 'pause') { isPaused = Boolean(args && args.paused); return null; }
      if (cmd === 'set_mute') { isMuted = Boolean(args && args.muted); return null; }
      if (cmd === 'snapshot') return { paused: isPaused, position_seconds: 1, duration_seconds: 30, muted: isMuted };
      return null;
    } } },
    addEventListener: (name, handler) => events.set(name, handler),
  };
  runUi(source, {
    document: doc,
    window: win,
    URL,
    Image: FakeImage,
    setInterval: () => 1,
    clearInterval: () => {},
    setTimeout: (fn, ms) => { const id = ++tSeq; timeouts.set(id, { fn, ms }); return id; },
    clearTimeout: (id) => { timeouts.delete(id); },
  });

  // Search triggers mountProgressiveThumb with a 500ms fallback timer
  elements.get('music-query').value = 'art';
  await elements.get('music-search').onsubmit({ preventDefault() {} });
  const thumb = elements.get('music-results').children[0].children[0].children[0];
  assert.equal(probes.length, 1);
  assert.equal(probes[0].src, trackHi.thumbnail_url);
  const fiveHundred = [...timeouts.values()].find((t) => t.ms === 500);
  assert.ok(fiveHundred, 'Expected 500ms fallback timer for progressive thumbnail');

  // Slow load: fire 500ms fallback -> mounts low-res lh3 (=w120-h120-l80-rj) with is-lowres
  fiveHundred.fn();
  assert.equal(thumb.children[0].src, 'https://lh3.googleusercontent.com/cover=w120-h120-l80-rj');
  assert.equal(thumb.children[0].className, 'is-lowres');

  // High-res completes -> appends high-res layer and adds is-loaded
  probes[0].onload();
  const hiImg = thumb.children.find((c) => c.src === trackHi.thumbnail_url);
  assert.ok(hiImg, 'Expected high-res image swapped in');
  assert.equal(hiImg.classList.contains('is-loaded'), true);

  // Fast load cancels the 500ms timer before it fires
  await elements.get('music-search').onsubmit({ preventDefault() {} });
  const beforeTimers = timeouts.size;
  probes[1].onload();
  assert.equal(timeouts.size, beforeTimers - 1, 'Fast high-res load must cancel 500ms fallback timer');

  // SVG hidden attribute sync on play/pause and mute
  await elements.get('music-results').children[0].children[0].onclick();
  await tick();
  assert.equal(elements.get('play-icon').getAttribute('hidden'), '');
  assert.equal(elements.get('pause-icon').getAttribute('hidden'), null);
  await elements.get('play-pause').onclick();
  await tick();
  assert.equal(elements.get('play-icon').getAttribute('hidden'), null);
  assert.equal(elements.get('pause-icon').getAttribute('hidden'), '');
  await elements.get('mute-music').onclick();
  await tick();
  assert.equal(elements.get('mute-icon-on').getAttribute('hidden'), '');
  assert.equal(elements.get('mute-icon-off').getAttribute('hidden'), null);
  assert.equal(attrs.size, 0);
});

test('search result rows delegate contextmenu events to __KYUUTUBE_CONTEXT_MENU__', async () => {
  const ctxCalls = [];
  function element(tag = '') {
    const elListeners = new Map();
    return {
      tag, children: [], textContent: '', hidden: false, disabled: false, value: '',
      append(...items) { this.children.push(...items); },
      replaceChildren(...items) { this.children = items.flatMap((item) => item.tag === 'fragment' ? item.children : [item]); },
      addEventListener(name, fn) {
        if (!elListeners.has(name)) elListeners.set(name, []);
        elListeners.get(name).push(fn);
      },
      dispatchEvent(evt) {
        for (const fn of elListeners.get(evt.type) || []) fn(evt);
      },
    };
  }
  const elements = new Map([...html.matchAll(/\bid="([^"]+)"/g)].map(([, id]) => [id, element()]));
  elements.get('track-volume').value = '70';
  const doc = {
    hidden: false,
    documentElement: { dataset: { accountVerified: 'true' } },
    getElementById: (id) => elements.get(id),
    createElement: element,
    createDocumentFragment: () => element('fragment'),
    addEventListener() {},
  };
  const win = {
    __KYUUTUBE_CONTEXT_MENU__: {
      open(event, item, meta) { ctxCalls.push({ event, item, meta }); },
    },
    __TAURI__: { core: { invoke: async (cmd) => (cmd === 'search_music' ? [track] : null) } },
    addEventListener() {},
  };
  runUi(source, { document: doc, window: win, setInterval: () => 1, clearInterval() {} });
  elements.get('music-query').value = 'song';
  await elements.get('music-search').onsubmit({ preventDefault() {} });
  const fakeEvent = { type: 'contextmenu', clientX: 50, clientY: 60 };
  elements.get('music-results').children[0].dispatchEvent(fakeEvent);
  assert.equal(ctxCalls.length, 1);
  assert.equal(ctxCalls[0].item.id, track.id);
  assert.deepEqual({ ...ctxCalls[0].meta }, { source: 'search' });
});
