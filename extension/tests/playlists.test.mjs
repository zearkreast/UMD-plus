// Unit tests for extension/src/page-playlists.js, which runs in the page: loaded
// here into a bare context with a stand-in for each browser call it wraps.

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import vm from 'node:vm';

const { describe, test } = process.env.VITEST ? await import('vitest') : await import('node:test');

const here = dirname(fileURLToPath(import.meta.url));
const source = readFileSync(join(here, '..', 'src', 'page-playlists.js'), 'utf8');

const PLAYLIST = '#EXTM3U\n#EXTINF:4,\nsegment.ts\n';

function page(fetchAnswer, scripts = []) {
  const reported = [];
  class FakeXhr {
    listeners = [];
    addEventListener(name, listener) {
      this.listeners.push([name, listener]);
    }
    send() {
      this.sent = true;
    }
    finish() {
      for (const [name, listener] of this.listeners) if (name === 'load') listener();
    }
  }
  const window = {
    fetch: () => (fetchAnswer instanceof Error ? Promise.reject(fetchAnswer) : Promise.resolve(fetchAnswer)),
  };
  const context = {
    window,
    XMLHttpRequest: FakeXhr,
    TextDecoder,
    Uint8Array,
    JSON,
    CustomEvent: class {
      constructor(name, init) {
        this.detail = init.detail;
      }
    },
    document: {
      scripts: scripts.map((textContent) => ({ textContent })),
      listeners: [],
      addEventListener(name, listener, capture) {
        this.listeners.push({ name, listener, capture });
      },
      dispatchEvent(event) {
        reported.push(JSON.parse(event.detail));
      },
    },
  };
  vm.runInNewContext(source, context);
  const loaded = (target) => {
    for (const { name, listener } of context.document.listeners) if (name === 'load') listener({ target });
  };
  return { window, FakeXhr, reported, loaded, document: context.document };
}

function xhr(FakeXhr, fields) {
  const request = new FakeXhr();
  Object.assign(request, { status: 200, responseType: '', responseURL: 'https://cdn.example/a.txt' }, fields);
  request.send();
  request.finish();
  return request;
}

const settled = () => new Promise((resolve) => setTimeout(resolve, 10));

describe('the playlists a player receives', () => {
  test('a script request keeps its answer, whatever the file is called', () => {
    const { FakeXhr, reported } = page();
    const request = xhr(FakeXhr, { responseText: PLAYLIST });
    assert.equal(request.sent, true);
    assert.deepEqual(reported, [{ url: 'https://cdn.example/a.txt', text: PLAYLIST }]);
  });

  test('a playlist fetched as bytes is read too', () => {
    const { FakeXhr, reported } = page();
    const bytes = new TextEncoder().encode(PLAYLIST);
    xhr(FakeXhr, { responseType: 'arraybuffer', response: bytes.buffer.slice(0, bytes.byteLength) });
    assert.equal(reported[0].text, PLAYLIST);
  });

  test('anything else goes past', () => {
    const { FakeXhr, reported } = page();
    xhr(FakeXhr, { responseText: '<html>' });
    xhr(FakeXhr, { responseText: PLAYLIST, status: 404 });
    xhr(FakeXhr, { responseType: 'arraybuffer', response: new Uint8Array(64).buffer });
    xhr(FakeXhr, { responseType: 'blob', response: {} });
    assert.deepEqual(reported, []);
  });

  test('a buffer already passed to a worker breaks nothing', () => {
    const { FakeXhr } = page();
    const moved = new ArrayBuffer(64);
    structuredClone(moved, { transfer: [moved] });
    assert.doesNotThrow(() => xhr(FakeXhr, { responseType: 'arraybuffer', response: moved }));
  });

  test('fetch hands the page its own response, body unread', async () => {
    const answer = new Response(PLAYLIST, { headers: { 'content-type': 'text/plain' } });
    Object.defineProperty(answer, 'url', { value: 'https://cdn.example/b.txt' });
    const { window, reported } = page(answer);

    const received = await window.fetch('b.txt');
    assert.equal(received, answer);
    await settled();
    assert.equal(await received.text(), PLAYLIST);
    await settled();
    assert.deepEqual(reported, [{ url: 'https://cdn.example/b.txt', text: PLAYLIST }]);
  });

  test('fetch never reads a type a playlist does not come in', async () => {
    const answer = new Response('{}', { headers: { 'content-type': 'application/json' } });
    const clone = answer.clone;
    let cloned = false;
    answer.clone = function () {
      cloned = true;
      return clone.call(this);
    };
    const { window } = page(answer);
    await window.fetch('b.json');
    await settled();
    assert.equal(cloned, false);
  });

  test('a long text answer is let go at its first bytes', async () => {
    const answer = new Response('not a playlist, and the rest of it never read', {
      headers: { 'content-type': 'text/plain' },
    });
    const { window, reported } = page(answer);
    await window.fetch('c.txt');
    await settled();
    assert.deepEqual(reported, []);
  });

  test('a failed fetch still fails for the page', async () => {
    const { window, reported } = page(new Error('offline'));
    await assert.rejects(() => window.fetch('x'), /offline/);
    assert.deepEqual(reported, []);
  });
});

function track(fields) {
  return {
    tagName: 'TRACK',
    kind: 'subtitles',
    src: 'https://cdn.example/nsub.php?v=abc&p=12',
    srclang: 'tr',
    label: 'Türkçe',
    track: {
      cues: [
        { startTime: 0.5, endTime: 3.503, text: 'Birisi bize doğru yaklaşıyor' },
        { startTime: 3661.25, endTime: 3662, text: '  İkinci satır\nve devamı ' },
      ],
    },
    ...fields,
  };
}

describe('the subtitles a player fetches for itself', () => {
  const VTT = 'WEBVTT\n\n00:00:03.628 --> 00:00:05.171\nÖNCEKİ BÖLÜMLERDE\n';
  const CONFIG =
    'window.NP_CONFIG = {"subtitles":[{"label":"T\\u00fcrk\\u00e7e","lang":"tr","forced":false,' +
    '"url":"https:\\/\\/p.example\\/nsub.php?v=AAA"},{"label":"T\\u00fcrk\\u00e7e Forced","lang":"tr",' +
    '"forced":true,"url":"https:\\/\\/p.example\\/nsub.php?v=BBB"}]};';

  function answer(text, type, url) {
    const response = new Response(text, { headers: { 'content-type': type } });
    Object.defineProperty(response, 'url', { value: url });
    return response;
  }

  test('a fetched WebVTT file is kept, named as the page set it up', async () => {
    const { window, reported } = page(answer(VTT, 'text/vtt; charset=UTF-8', 'https://p.example/nsub.php?v=BBB&p=f5'), [CONFIG]);
    await window.fetch('nsub.php');
    await settled();
    assert.deepEqual(reported, [
      { url: 'https://p.example/nsub.php?v=BBB&p=f5', text: VTT, label: 'Türkçe Forced', lang: 'tr' },
    ]);
  });

  test('one the page never named is kept without a name', async () => {
    const { window, reported } = page(answer(VTT, 'text/vtt', 'https://p.example/other.vtt'), [CONFIG]);
    await window.fetch('other.vtt');
    await settled();
    assert.deepEqual(reported, [{ url: 'https://p.example/other.vtt', text: VTT, label: '', lang: '' }]);
  });

  test('a script request for a subtitle file is kept too', () => {
    const { FakeXhr, reported } = page(undefined, [CONFIG]);
    xhr(FakeXhr, { responseText: VTT, responseURL: 'https://p.example/nsub.php?v=AAA&p=12&b=x' });
    assert.equal(reported[0].label, 'Türkçe');
  });
});

describe('the subtitles a page loads', () => {
  test('a loaded track is rebuilt from its cues, without asking for the file again', () => {
    const { reported, document, loaded } = page();
    assert.ok(document.listeners.some(({ name, capture }) => name === 'load' && capture === true));
    loaded(track());
    assert.deepEqual(reported, [
      {
        url: 'https://cdn.example/nsub.php?v=abc&p=12',
        lang: 'tr',
        label: 'Türkçe',
        text:
          'WEBVTT\n\n00:00:00.500 --> 00:00:03.503\nBirisi bize doğru yaklaşıyor\n' +
          '\n01:01:01.250 --> 01:01:02.000\nİkinci satır\nve devamı\n',
      },
    ]);
  });

  test('chapters, metadata, empty and unloaded tracks are left alone', () => {
    const { reported, loaded } = page();
    loaded(track({ kind: 'chapters' }));
    loaded(track({ kind: 'metadata' }));
    loaded(track({ track: { cues: [] } }));
    loaded(track({ track: { cues: null } }));
    loaded(track({ src: '' }));
    loaded({ tagName: 'IMG' });
    assert.deepEqual(reported, []);
  });

  test('a track with no kind is taken as subtitles', () => {
    const { reported, loaded } = page();
    loaded(track({ kind: '' }));
    assert.equal(reported.length, 1);
  });
});
