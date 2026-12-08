// Runs in the page, ahead of its scripts. Full build only.
//
// A player whose playlists take a one-use token cannot be asked again, by the
// app or from inside the page, so what it was answered is the only copy. Other
// responses go unread: a playlist is told by its first bytes.
//
// Nothing here can reach the extension, so each playlist, and each subtitle
// track the page loaded, goes out in an event for playlist-relay.js. A page can send that event too, so the worker believes
// none of it.

(() => {
  const EVENT = 'universal-downloader-playlist';
  const MAX_CHARS = 4 * 1024 * 1024;
  const SIGNATURE = /^﻿?\s*#EXTM3U/;
  const PEEK_BYTES = 16;
  // A playlist comes under its own type or passed off as text. Nothing else is
  // cloned, so a video is never read twice.
  const PLAYLIST_TYPE = /mpegurl|^text\/plain|octet-stream|^$/i;

  function report(url, text) {
    if (!url || text.length > MAX_CHARS || !SIGNATURE.test(text)) return;
    document.dispatchEvent(new CustomEvent(EVENT, { detail: JSON.stringify({ url, text }) }));
  }

  function readXhr(xhr) {
    if (xhr.status < 200 || xhr.status > 299) return;
    if (xhr.responseType === '' || xhr.responseType === 'text') {
      report(xhr.responseURL, xhr.responseText);
    } else if (xhr.responseType === 'arraybuffer' && xhr.response?.byteLength <= MAX_CHARS) {
      const head = new TextDecoder().decode(new Uint8Array(xhr.response, 0, Math.min(PEEK_BYTES, xhr.response.byteLength)));
      if (SIGNATURE.test(head)) report(xhr.responseURL, new TextDecoder().decode(xhr.response));
    }
  }

  const send = XMLHttpRequest.prototype.send;
  XMLHttpRequest.prototype.send = function (...args) {
    this.addEventListener('load', () => {
      try {
        readXhr(this);
      } catch {
        // A buffer the player has already passed to a worker.
      }
    });
    return send.apply(this, args);
  };

  async function readFetch(response) {
    if (!response.ok || !PLAYLIST_TYPE.test(response.headers.get('content-type') ?? '')) return;
    const reader = response.clone().body?.getReader();
    if (!reader) return;
    const decoder = new TextDecoder();
    let text = '';
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      text += decoder.decode(value, { stream: true });
      if (text.length > MAX_CHARS || (text.length >= PEEK_BYTES && !SIGNATURE.test(text))) {
        await reader.cancel();
        return;
      }
    }
    report(response.url, text);
  }

  const original = window.fetch;
  window.fetch = function (...args) {
    const answer = original.apply(this, args);
    // Attached first, so the clone is taken before the page reads the body.
    answer.then(readFetch).catch(() => {});
    return answer;
  };

  // Subtitles a <track> loaded. The browser fetched the file itself and parsed
  // it into cues, so the text is rebuilt from those rather than asked for
  // again: some players' subtitle addresses are good for the player's own
  // request only.
  const SUBTITLE_EVENT = 'universal-downloader-subtitle';
  const SUBTITLE_MAX_CHARS = 2 * 1024 * 1024;

  function stamp(seconds) {
    const total = Math.max(0, Math.round(seconds * 1000));
    const pad = (value, width) => String(value).padStart(width, '0');
    const hours = Math.floor(total / 3600000);
    const minutes = Math.floor(total / 60000) % 60;
    const secs = Math.floor(total / 1000) % 60;
    return `${pad(hours, 2)}:${pad(minutes, 2)}:${pad(secs, 2)}.${pad(total % 1000, 3)}`;
  }

  function vttOf(cues) {
    let text = 'WEBVTT\n';
    for (const cue of cues) {
      if (typeof cue.text !== 'string' || !(cue.endTime > cue.startTime)) continue;
      text += `\n${stamp(cue.startTime)} --> ${stamp(cue.endTime)}\n${cue.text.trim()}\n`;
      if (text.length > SUBTITLE_MAX_CHARS) return null;
    }
    return text;
  }

  function readTrack(element) {
    const kind = (element.kind || 'subtitles').toLowerCase();
    if (kind !== 'subtitles' && kind !== 'captions') return;
    const cues = element.track?.cues;
    if (!element.src || !cues || cues.length === 0) return;
    const text = vttOf(Array.from(cues));
    if (!text) return;
    const detail = { url: element.src, text, lang: element.srclang || '', label: element.label || '' };
    document.dispatchEvent(new CustomEvent(SUBTITLE_EVENT, { detail: JSON.stringify(detail) }));
  }

  // A track's load does not bubble, so it is heard on the way down.
  document.addEventListener(
    'load',
    (event) => {
      if (event.target?.tagName !== 'TRACK') return;
      try {
        readTrack(event.target);
      } catch {
        // A track whose cues the page took away again.
      }
    },
    true,
  );
})();
