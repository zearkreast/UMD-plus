// Captures up-to-date English (docs/screens/) and Turkish (docs/screens/tr/)
// screenshots directly from the built React interface (dist/) with mock-tauri.js
// injected, via headless Chrome.
//
// Run: npm run build && node scripts/generate/readme-screens.mjs

import { spawn } from 'node:child_process';
import { createServer } from 'node:http';
import { existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, extname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = join(dirname(fileURLToPath(import.meta.url)), '..', '..');
const distDir = join(repo, 'dist');
const mockPath = join(repo, 'scripts', 'dev', 'ui-preview', 'mock-tauri.js');
const CHROME = process.env.CHROME || 'C:/Program Files/Google/Chrome/Application/chrome.exe';
const CDP_PORT = 9333;

const MIME = {
  '.html': 'text/html; charset=utf-8',
  '.js': 'text/javascript; charset=utf-8',
  '.css': 'text/css; charset=utf-8',
  '.woff2': 'font/woff2',
  '.svg': 'image/svg+xml',
  '.png': 'image/png',
  '.json': 'application/json',
};

const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));

function startStaticServer() {
  const indexHtml = readFileSync(join(distDir, 'index.html'), 'utf8');
  const mockJs = readFileSync(mockPath, 'utf8');
  const injected = indexHtml.replace('<head>', `<head><script>${mockJs}</script>`);

  const server = createServer((req, res) => {
    const pathname = new URL(req.url, 'http://127.0.0.1').pathname;
    if (pathname === '/' || pathname === '/index.html') {
      res.writeHead(200, { 'Content-Type': MIME['.html'] });
      res.end(injected);
      return;
    }
    const filePath = join(distDir, pathname.replace(/^\/+/, ''));
    if (existsSync(filePath)) {
      res.writeHead(200, { 'Content-Type': MIME[extname(filePath)] || 'application/octet-stream' });
      res.end(readFileSync(filePath));
      return;
    }
    res.writeHead(404);
    res.end('Not found');
  });

  return new Promise((resolve) => {
    server.listen(0, '127.0.0.1', () => {
      const { port } = server.address();
      resolve({ server, baseUrl: `http://127.0.0.1:${port}` });
    });
  });
}

function startChrome(userDataDir) {
  return spawn(
    CHROME,
    [
      '--headless=new',
      `--remote-debugging-port=${CDP_PORT}`,
      `--user-data-dir=${userDataDir}`,
      '--no-first-run',
      '--no-default-browser-check',
      '--disable-gpu',
      '--hide-scrollbars',
      '--mute-audio',
      'about:blank',
    ],
    { stdio: 'ignore' },
  );
}

async function waitForCdpTarget() {
  for (let i = 0; i < 40; i += 1) {
    try {
      const res = await fetch(`http://127.0.0.1:${CDP_PORT}/json/list`);
      const targets = await res.json();
      const page = targets.find((t) => t.type === 'page' && t.webSocketDebuggerUrl);
      if (page) return page.webSocketDebuggerUrl;
    } catch {
      // Chrome still starting up.
    }
    await sleep(150);
  }
  throw new Error('Timed out waiting for headless Chrome CDP');
}

function connectCdp(url) {
  return new Promise((resolve, reject) => {
    const ws = new WebSocket(url);
    let nextId = 1;
    const pending = new Map();

    ws.addEventListener('message', (event) => {
      const msg = JSON.parse(event.data);
      if (msg.id && pending.has(msg.id)) {
        const { res, rej } = pending.get(msg.id);
        pending.delete(msg.id);
        if (msg.error) rej(new Error(msg.error.message));
        else res(msg.result);
      }
    });

    ws.addEventListener('open', () => {
      const send = (method, params = {}) =>
        new Promise((res, rej) => {
          const id = nextId++;
          pending.set(id, { res, rej });
          ws.send(JSON.stringify({ id, method, params }));
        });
      resolve({ ws, send });
    });

    ws.addEventListener('error', (err) => reject(err));
  });
}

async function evalJs(send, expression) {
  const res = await send('Runtime.evaluate', {
    expression,
    awaitPromise: true,
    returnByValue: true,
  });
  if (res.exceptionDetails) {
    throw new Error(res.exceptionDetails.exception?.description || 'Runtime.evaluate failed');
  }
  return res.result?.value;
}

async function waitForSelector(send, selector, timeoutMs = 10000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const found = await evalJs(send, `Boolean(document.querySelector(${JSON.stringify(selector)}))`);
    if (found) return;
    await sleep(120);
  }
  throw new Error(`Timed out waiting for selector: ${selector}`);
}

async function setInputValue(send, selector, value) {
  await evalJs(
    send,
    `(() => {
      const el = document.querySelector(${JSON.stringify(selector)});
      if (!el) throw new Error('missing input');
      const setter = Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value').set;
      setter.call(el, ${JSON.stringify(value)});
      el.dispatchEvent(new Event('input', { bubbles: true }));
      el.focus();
    })()`,
  );
}

async function pressEnter(send) {
  for (const type of ['keyDown', 'keyUp']) {
    await send('Input.dispatchKeyEvent', {
      type,
      key: 'Enter',
      code: 'Enter',
      windowsVirtualKeyCode: 13,
      nativeVirtualKeyCode: 13,
      text: '\r',
    });
  }
}

async function capture(send, filePath) {
  await evalJs(send, `document.activeElement?.blur()`);
  await sleep(450);
  const { data } = await send('Page.captureScreenshot', { format: 'png' });
  writeFileSync(filePath, Buffer.from(data, 'base64'));
  console.log('Saved', filePath.replace(repo + '\\', '').replace(repo + '/', ''));
}

async function captureLocale(send, baseUrl, lang, outDir) {
  mkdirSync(outDir, { recursive: true });

  await send('Emulation.setDeviceMetricsOverride', {
    width: 1200,
    height: 760,
    deviceScaleFactor: 1.5,
    mobile: false,
  });

  await send('Page.navigate', { url: `${baseUrl}/?lang=${lang}&theme=dark` });
  await waitForSelector(send, 'input[inputmode="url"]');
  await sleep(300);
  await setInputValue(send, 'input[inputmode="url"]', 'https://www.youtube.com/watch?v=listed');
  await pressEnter(send);
  await sleep(900);
  await capture(send, join(outDir, 'home.png'));

  await setInputValue(send, 'input[inputmode="url"]', 'https://open.spotify.com/album/midnight-harbour');
  await pressEnter(send);
  await sleep(900);
  await capture(send, join(outDir, 'playlist.png'));

  await evalJs(send, `document.querySelector('[data-tour="nav-downloads"]')?.click()`);
  await sleep(650);
  await capture(send, join(outDir, 'downloads.png'));

  await evalJs(send, `document.querySelector('[data-tour="nav-editor"]')?.click()`);
  await sleep(650);
  await capture(send, join(outDir, 'editor.png'));

  await send('Emulation.setDeviceMetricsOverride', {
    width: 390,
    height: 844,
    deviceScaleFactor: 2,
    mobile: true,
  });
  await send('Page.navigate', { url: `${baseUrl}/?platform=android&lang=${lang}&theme=dark` });
  await waitForSelector(send, 'input[inputmode="url"]');
  await sleep(300);
  await setInputValue(send, 'input[inputmode="url"]', 'https://www.youtube.com/watch?v=listed');
  await pressEnter(send);
  await sleep(900);
  await capture(send, join(outDir, 'phone.png'));
}

async function main() {
  if (!existsSync(join(distDir, 'index.html'))) {
    throw new Error('dist/index.html missing; run npm run build first');
  }
  const { server, baseUrl } = await startStaticServer();
  const profileDir = join(tmpdir(), `umd-screens-${Date.now()}`);
  const chrome = startChrome(profileDir);

  try {
    const wsUrl = await waitForCdpTarget();
    const { ws, send } = await connectCdp(wsUrl);
    await send('Page.enable');
    await send('Runtime.enable');

    await captureLocale(send, baseUrl, 'en', join(repo, 'docs', 'screens'));
    await captureLocale(send, baseUrl, 'tr', join(repo, 'docs', 'screens', 'tr'));

    ws.close();
  } finally {
    chrome.kill();
    server.close();
    await sleep(300);
    try {
      rmSync(profileDir, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    } catch {
      // Windows Chrome can hold temp profile locks briefly after exit.
    }
  }
}

main().catch((err) => {
  console.error(err);
  process.exit(1);
});
