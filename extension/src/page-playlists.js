// Runs in the page, ahead of its scripts. Full build only.
//
// A player whose playlists take a one-use token cannot be asked again, by the
// app or from inside the page, so what it was answered is the only copy. The
// same goes for the subtitles a player fetches for itself. Other responses go
// unread: a playlist or a WebVTT file is told by its first bytes.
//
// Nothing here can reach the extension, so each playlist and each subtitle
// file goes out in an event for playlist-relay.js. A page can send that event
// too, so the worker believes none of it.

(() => {
  const EVENT = 'universal-downloader-playlist';
  const SUBTITLE_EVENT = 'universal-downloader-subtitle';
  const MAX_CHARS = 4 * 1024 * 1024;
  const SUBTITLE_MAX_CHARS = 2 * 1024 * 1024;
  const SIGNATURE = /^﻿?\s*#EXTM3U/;
  const SUBTITLE_SIGNATURE = /^﻿?WEBVTT/;
  const PEEK_BYTES = 16;
  // A playlist or subtitle file comes under its own type or passed off as
  // text. Nothing else is cloned, so a video is never read twice.
  const READ_TYPE = /mpegurl|^text\/plain|^text\/vtt|octet-stream|^$/i;

  function report(url, text) {
    if (!url) return;
    if (SIGNATURE.test(text) && text.length <= MAX_CHARS) {
      document.dispatchEvent(new CustomEvent(EVENT, { detail: JSON.stringify({ url, text }) }));
    } else if (SUBTITLE_SIGNATURE.test(text) && text.length <= SUBTITLE_MAX_CHARS) {
      reportSubtitle({ url, text, ...namedInPage(url) });
    }
  }

  function reportSubtitle(detail) {
    document.dispatchEvent(new CustomEvent(SUBTITLE_EVENT, { detail: JSON.stringify(detail) }));
  }

  const wanted = (text) => SIGNATURE.test(text) || SUBTITLE_SIGNATURE.test(text);

  // A player that fetches its own subtitles was told about them in the page,
  // usually in a setup object holding the address with its name and language
  // beside it. The address fetched may carry a parameter or two the player
  // added, so those are taken off the end until it is found.
  const LABEL = /["']?(?:label|name|title)["']?\s*:\s*"((?:[^"\\]|\\.){1,80})"/i;
  const LANGUAGE = /["']?(?:srclang|lang|language)["']?\s*:\s*"([A-Za-z]{2,3}(?:[-_][A-Za-z0-9]{1,8})?)"/i;

  function namedInPage(url) {
    try {
      const sources = Array.from(document.scripts ?? [], (script) => script.textContent ?? '');
      let address = url;
      for (let tries = 0; tries < 3 && address; tries += 1) {
        for (const forms of [address, address.replaceAll('/', '\\/')]) {
          for (const source of sources) {
            const at = source.indexOf(forms);
            if (at === -1) continue;
            const start = source.lastIndexOf('{', at);
            const end = source.indexOf('}', at);
            if (start === -1 || end === -1) continue;
            const body = source.slice(start, end + 1);
            const label = LABEL.exec(body)?.[1];
            const lang = LANGUAGE.exec(body)?.[1];
            return { label: label ? JSON.parse(`"${label}"`) : '', lang: lang ?? '' };
          }
        }
        const cut = address.lastIndexOf('&');
        address = cut > address.indexOf('?') ? address.slice(0, cut) : '';
      }
    } catch {
      // A name that does not read is no name.
    }
    return { label: '', lang: '' };
  }

  function readXhr(xhr) {
    if (xhr.status < 200 || xhr.status > 299) return;
    if (xhr.responseType === '' || xhr.responseType === 'text') {
      report(xhr.responseURL, xhr.responseText);
    } else if (xhr.responseType === 'arraybuffer' && xhr.response?.byteLength <= MAX_CHARS) {
      const head = new TextDecoder().decode(new Uint8Array(xhr.response, 0, Math.min(PEEK_BYTES, xhr.response.byteLength)));
      if (wanted(head)) report(xhr.responseURL, new TextDecoder().decode(xhr.response));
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
    if (!response.ok || !READ_TYPE.test(response.headers.get('content-type') ?? '')) return;
    const reader = response.clone().body?.getReader();
    if (!reader) return;
    const decoder = new TextDecoder();
    let text = '';
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      text += decoder.decode(value, { stream: true });
      if (text.length > MAX_CHARS || (text.length >= PEEK_BYTES && !wanted(text))) {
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
  // again.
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
    reportSubtitle({ url: element.src, text, lang: element.srclang || '', label: element.label || '' });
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
