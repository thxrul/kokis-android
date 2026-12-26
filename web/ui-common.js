// Shared frontend helpers. Loaded before native-account.js, music.js and shell.js.
(() => {
  const ALLOWED_THUMB_HOSTS = new Set([
    'lh3.googleusercontent.com',
    'i.ytimg.com',
    'is1-ssl.mzstatic.com',
    'is2-ssl.mzstatic.com',
    'is3-ssl.mzstatic.com',
    'is4-ssl.mzstatic.com',
    'is5-ssl.mzstatic.com',
    'cdn-images.dzcdn.net',
    'e-cdns-images.dzcdn.net',
  ]);
  const YT_ID_RE = /^[A-Za-z0-9_-]{11}$/;
  const YT_4X3_THUMB_RE = /^https:\/\/i\.ytimg\.com\/vi\/[^/]+\/(?:hqdefault|sddefault|default)\.jpg(?:\?.*)?$/i;
  const IS_TAURI_RUNTIME = Boolean(typeof window.__TAURI_INTERNALS__ === 'object' && window.__TAURI_INTERNALS__);
  const thumbCache = new Map();

  const isYt4x3Thumb = (url) => Boolean(typeof url === 'string' && YT_4X3_THUMB_RE.test(url));

  function isAppleWebView(platformOverride) {
    const rawPlatform = typeof platformOverride === 'string' && platformOverride
      ? platformOverride
      : (typeof document !== 'undefined' && document?.documentElement?.dataset?.platform) || '';
    const platform = rawPlatform.trim().toLowerCase();
    if (platform === 'ios' || platform === 'ipados' || platform === 'macos' || platform === 'darwin') {
      return true;
    }
    if (platform === 'android' || platform === 'windows' || platform === 'linux') {
      return false;
    }
    const ua = typeof navigator !== 'undefined' && typeof navigator.userAgent === 'string'
      ? navigator.userAgent
      : '';
    return /\b(iPhone|iPad|iPod|Macintosh|Mac OS X)\b/i.test(ua) && !/\bAndroid\b/i.test(ua);
  }

  function cachedArtSrc(safeUrl, platformOverride) {
    if (!IS_TAURI_RUNTIME || !safeUrl) return safeUrl;
    const prefix = isAppleWebView(platformOverride)
      ? 'kyuuart://localhost/img?u='
      : 'http://kyuuart.localhost/img?u=';
    return `${prefix}${encodeURIComponent(safeUrl)}`;
  }

  function safeThumbUrl(url) {
    if (typeof url !== 'string' || !url) return '';
    const cached = thumbCache.get(url);
    if (cached !== undefined) return cached;
    let result = '';
    try {
      const parsed = new URL(url);
      if (parsed.protocol === 'https:' && ALLOWED_THUMB_HOSTS.has(parsed.hostname)) {
        result = parsed.href;
      }
    } catch (_) { /* Reject invalid or non-allowlisted thumbnail URLs. */ }
    if (thumbCache.size >= 1024) {
      const oldest = thumbCache.keys().next().value;
      if (oldest !== undefined) thumbCache.delete(oldest);
    }
    thumbCache.set(url, result);
    return result;
  }

  function deriveLowResThumb(url, trackId) {
    if (typeof url === 'string' && url) {
      try {
        const parsed = new URL(url);
        if (parsed.protocol === 'https:' && parsed.hostname === 'lh3.googleusercontent.com') {
          if (/=w\d+-h\d+[^/]*$/.test(parsed.pathname)) {
            return `${parsed.origin}${parsed.pathname.replace(/=w\d+-h\d+[^/]*$/, '=w120-h120-l80-rj')}${parsed.search}`;
          }
          if (/=s\d+[^/]*$/.test(parsed.pathname)) {
            return `${parsed.origin}${parsed.pathname.replace(/=s\d+[^/]*$/, '=w120-h120-l80-rj')}${parsed.search}`;
          }
        }
      } catch (_) { /* Fallback to YouTube mqdefault below. */ }
    }
    if (typeof trackId === 'string' && YT_ID_RE.test(trackId)) {
      return `https://i.ytimg.com/vi/${trackId}/mqdefault.jpg`;
    }
    return '';
  }

  function makeThumbImg(src, extraClass) {
    const img = document.createElement('img');
    img.src = cachedArtSrc(src);
    img.alt = '';
    img.loading = 'lazy';
    img.decoding = 'async';
    const classes = [];
    if (extraClass) classes.push(extraClass);
    if (isYt4x3Thumb(src)) classes.push('yt-4x3-crop');
    if (classes.length) img.className = classes.join(' ');
    return img;
  }

  function setSvgHidden(el, hide) {
    if (!el) return;
    el.hidden = Boolean(hide);
    if (hide) el.setAttribute?.('hidden', '');
    else el.removeAttribute?.('hidden');
  }

  function createSvgIcon(defs, className = 'icon icon-sm') {
    const make = (tag) => (typeof document.createElementNS === 'function'
      ? document.createElementNS('http://www.w3.org/2000/svg', tag)
      : document.createElement(tag));
    const svg = make('svg');
    svg.setAttribute?.('class', className);
    svg.setAttribute?.('viewBox', '0 0 24 24');
    svg.setAttribute?.('aria-hidden', 'true');
    if (typeof svg.setAttribute !== 'function') svg.className = className;
    for (const d of defs) {
      if (typeof d === 'string') {
        const p = make('path');
        p.setAttribute?.('d', d);
        svg.append(p);
      } else if (d && typeof d === 'object' && d.tag) {
        const node = make(d.tag);
        if (d.attrs) {
          for (const [k, v] of Object.entries(d.attrs)) node.setAttribute?.(k, String(v));
        }
        svg.append(node);
      }
    }
    return svg;
  }

  function describeError(error, fallback = 'Something went wrong. Please try again.') {
    const raw = String(error ?? '').replace(/^error:\s*/i, '').trim();
    if (!raw) return fallback;
    const low = raw.toLowerCase();
    if (/quota|storage.*full|not enough space|no space left/.test(low)) {
      return 'There is not enough space. Remove saved tracks or raise the download quota.';
    }
    if (/already in progress/.test(low)) return 'This download is already running.';
    if (/ads|ad metadata/.test(low)) return 'This track needs ads that the player cannot handle.';
    if (/cancelled|canceled/.test(low)) return 'Playback stopped.';
    if (/protected|not allow playback|supported native|drm/.test(low)) {
      return 'This track cannot play because the audio stream is protected.';
    }
    if (/libmpv|platform runtime|audio player/.test(low)) return 'The audio player is not available in this build.';
    if (/timed out|timeout/.test(low)) return 'The request took too long. Try again.';
    if (/could not reach|connection|offline|network|failed to connect|dns/.test(low)) {
      return 'Could not connect. Check your internet connection and try again.';
    }
    if (/401|403|unauthorized|expired|revoked|sign in|rejected authorization|invalid_grant/.test(low)) {
      return 'Your sign-in has expired. Sign in again, then retry.';
    }
    if (/429|rate limit|too many requests/.test(low)) return 'YouTube is limiting requests. Wait a minute and try again.';
    if (/not found|unavailable|no longer/.test(low)) return 'This item is no longer available.';
    if (/invalid|shorter|enter a/.test(low)) return raw;
    if (/task failed|did not finish/.test(low)) return fallback;
    return raw.length <= 180 ? raw : fallback;
  }

  window.__KYUUTUBE_UI__ = {
    safeThumbUrl,
    cachedArtSrc,
    deriveLowResThumb,
    makeThumbImg,
    setSvgHidden,
    createSvgIcon,
    isYt4x3Thumb,
    describeError,
  };
})();
