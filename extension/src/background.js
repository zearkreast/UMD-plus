// The browser half of Universal Media Downloader+. It notices the videos and sounds
// the open tabs play, so the popup can list them, and hands the one the user
// picks to the app.
// <full>
//
// It also lends the app this profile's YouTube and TikTok sessions, each only
// while the user has turned its switch on, so the members-only videos the user
// pays for and the age-restricted posts their account may see can be
// downloaded. With a third switch, "Session on other sites", it lends one
// more: the sign-in of the site a press of İndir is on, read at that press and
// for that press only. All of that goes through the same channel as the list.
//
// The Chrome Web Store build lends nothing (edition.js): every block
// fenced like this one is cut out of it, and it asks for no `cookies` or
// `alarms` permission.
// </full>
//
// Everything that leaves the browser goes through one-shot `sendNativeMessage`
// to the app's own helper on this computer, rather than a long-lived
// `connectNative` port. A port would be the obvious choice for a connection
// that lives as long as the browser, but an MV3 service worker does not live
// that long -- Chrome tears it down after about thirty seconds idle and takes
// the port with it. A one-shot send starts the host, says one thing, reads one
// answer and is done, and the worker may be collected the instant it returns.
// Nothing here talks to any server.
//
// The same short life is why what the worker learns about a tab is kept in
// `chrome.storage.session` rather than in a variable, and why every listener
// is registered synchronously at the top of this file: Chrome only delivers an
// event that wakes the worker to a listener that exists by the time the
// script's first run ends.
//
// The wire format is src-tauri/src/bridge/protocol.rs. Field names come from
// there, not from taste.

import { NOTICES, detailMeta, firstMeta, problemOf } from './describe.js';
import { STORE } from './edition.js';
import {
  MAX_ITEMS,
  classify,
  cleanTitle,
  contextPayload,
  dedupeKey,
  headerMap,
  isHttpUrl,
  normaliseFrame,
  normalisePick,
  parseDash,
  parseHls,
  pageChoice,
  pickedRow,
  protectedService,
  rows,
  samePage,
  sizeFrom,
  toPayload,
  tooSmall,
  unlisted,
} from './media.js';
// <full>
import {
  OTHER,
  SITES,
  onTikTok,
  otherSiteOf,
  pushHead,
  signedIn,
  siteOfDomain,
  siteOfUrl,
  worthPushing,
  LENT_FIRST,
  reloadFor,
  tabsListMedia,
} from './sessions.js';
// </full>

const HOST_NAME = 'com.universaldownloader.bridge';
const WIRE_VERSION = 1;

// <full>
// Long enough that signing in -- which writes a dozen cookies in a burst --
// produces one push rather than a dozen, short enough that the app is usable by
// the time the user has switched windows.
const PUSH_DEBOUNCE_MS = 3000;

// How often a profile the app has switched off asks whether it has been
// switched back on, when all that prompted it is a cookie change. YouTube
// rewrites a cookie on most page loads, and every ask starts the helper.
const DISABLED_ASK_MS = 10 * 60 * 1000;

const REFRESH_ALARM = 'refresh';
// </full>

// What the switches keep in storage.local. The store build has no switches,
// and clears these out of a copy updated from an earlier version that had them.
const OFF_KEY = 'linkOff';
const TIKTOK_KEY = 'tiktokOn';
// Reddit's, X's and Threads' switches, kept the way TikTok's is.
const SITE_KEYS = Object.freeze({ tiktok: TIKTOK_KEY, reddit: 'redditOn', x: 'xOn', threads: 'threadsOn' });
const OTHER_KEY = 'otherOn';
const LINK_KEY = 'link';
const TAB_PREFIX = 'tab:';
const PICK_PREFIX = 'pick:';

// How long the popup is kept waiting on the page. A tab showing a dialog does
// not run injected scripts until the dialog is dismissed, and a popup that sits
// blank until then is worse than one that lists what the requests showed.
const COLLECT_TIMEOUT_MS = 1500;
const MANIFEST_TIMEOUT_MS = 2500;
const MANIFEST_MAX_BYTES = 256 * 1024;
// <full>
// A three-hour film cut into two-second pieces, with a token on every address,
// comes to about 2 MB. Session storage holds 10 MB across all tabs.
const PLAYLIST_MAX_CHARS = 4 * 1024 * 1024;
const PLAYLISTS_MAX_CHARS = 8 * 1024 * 1024;
const SUBTITLE_MAX_CHARS = 2 * 1024 * 1024;
const MAX_SUBTITLES = 8;
// </full>
const MANIFESTS_PER_SCAN = 16;

// Cached as a promise rather than a value: two events can arrive before the
// first read of storage resolves, and two callers each minting a UUID would
// hand the app two identities for one profile, which reaches the user as a
// connection that keeps unbinding itself.
let profileIdPromise = null;

function profileId() {
  profileIdPromise ??= (async () => {
    const stored = await chrome.storage.local.get('profileId');
    if (typeof stored.profileId === 'string' && stored.profileId !== '') {
      return stored.profileId;
    }
    const minted = crypto.randomUUID();
    await chrome.storage.local.set({ profileId: minted });
    return minted;
  })();
  return profileIdPromise;
}

// Fixed for the session, and asked on every message to the app.
let familyPromise = null;

function browserFamily() {
  familyPromise ??= detectBrowserFamily();
  return familyPromise;
}

async function detectBrowserFamily() {
  const agent = navigator.userAgent;
  if (/\bFirefox\//.test(agent)) return 'firefox';
  if (/\bEdg\//.test(agent)) return 'edge';
  if (/\bOPR\//.test(agent)) return 'opera';
  if (/\bVivaldi\//.test(agent)) return 'vivaldi';
  // Brave reports itself as Chrome and is only distinguishable by asking, so
  // this has to come before the Chrome test rather than after it.
  try {
    if (navigator.brave && (await navigator.brave.isBrave())) return 'brave';
  } catch {
    // An older or stricter build without the hook; Chrome is the right guess.
  }
  if (/\bChrome\//.test(agent)) return 'chrome';
  if (/\bChromium\//.test(agent)) return 'chromium';
  return 'unknown';
}

// The `Peer` every request carries. `profileLabel` is deliberately absent:
// Chrome gives an extension no way to read the profile's display name, so the
// app names the browser alone rather than inventing a label.
async function peer() {
  return {
    v: WIRE_VERSION,
    profileId: await profileId(),
    browser: await browserFamily(),
    extensionVersion: chrome.runtime.getManifest().version,
  };
}

// Chrome reports "no app" and "the app refused you" as plain English in
// `lastError`, with nothing machine-readable to switch on. Translating the two
// that have different advice attached, here and once, keeps that string out of
// the popup -- which is the only place the user would otherwise meet it.
function transportFailure(text) {
  const message = text ?? '';
  if (/not found/i.test(message)) return { ok: false, code: 'notInstalled', message };
  if (/forbidden/i.test(message)) return { ok: false, code: 'forbidden', message };
  return { ok: false, code: 'unreachable', message };
}

// Every answer comes back in one of two shapes, `{ ok: true, status }` or
// `{ ok: false, code, message }`, whatever went wrong and wherever.
function sendNative(request) {
  return new Promise((resolve) => {
    try {
      chrome.runtime.sendNativeMessage(HOST_NAME, request, (response) => {
        const failure = chrome.runtime.lastError;
        if (failure) {
          resolve(transportFailure(failure.message));
          return;
        }
        if (!response || typeof response !== 'object') {
          resolve({ ok: false, code: 'unreachable', message: '' });
          return;
        }
        if (response.ok === true) {
          // <full>
          void reloadIfUpdated(response.status);
          // </full>
          resolve({ ok: true, status: response.status ?? null, preview: response.preview ?? null });
          return;
        }
        resolve({
          ok: false,
          code: response.error?.code ?? 'internal',
          message: response.error?.message ?? '',
        });
      });
    } catch (error) {
      resolve(transportFailure(String(error)));
    }
  });
}

// <full>
// What the host last said about this profile, kept so the pushes nobody
// pressed a button for know whether one is wanted:
//
// - 'bound': this profile holds the binding and the app's switch is on. The
//   only state a push is for.
// - 'disabled': it holds the binding, but the switch in the app is off. The
//   host refuses pushes and the popup draws the switch off, so no cookies are
//   sent; but the app can be switched back on without this extension hearing
//   of it, so it is asked again, with a status request that carries none.
// - 'unbound': another profile holds the binding, or none does. Only Claim
//   binds, and Claim is a session switch in the popup, so there is nothing to
//   ask until someone presses one.
//
// The binding is one for both sites: whichever switch claimed it, the other
// lends through the same one. Without this a profile that never turned a
// session on would launch the helper after every YouTube cookie change, only
// to be refused each time.
function linkOf(result) {
  if (result.ok && typeof result.status?.bound === 'boolean') {
    if (!result.status.bound) return 'unbound';
    return result.status.enabled === true ? 'bound' : 'disabled';
  }
  if (!result.ok && result.code === 'unpaired') return 'unbound';
  // Refused for the app's switch. Pushes are refused that way before the host
  // looks at the binding, so a profile that turns out not to hold it is told
  // so by the status request this leads to, and stops asking then.
  if (!result.ok && result.code === 'disabled') return 'disabled';
  return undefined;
}
// </full>

async function callHost(request) {
  const result = await sendNative(request);
  // <full>
  // Remembered for the cookie listener's sake.
  const link = linkOf(result);
  if (link !== undefined) {
    try {
      await chrome.storage.local.set({ [LINK_KEY]: link });
    } catch {
      // Storage being unavailable is not a reason to drop the answer we have.
    }
  }
  // </full>
  return result;
}

async function storedLink() {
  try {
    return (await chrome.storage.local.get(LINK_KEY))[LINK_KEY];
  } catch {
    return undefined;
  }
}

// <full>
// Whether the user turned the YouTube session off from the popup.
//
// The app forgetting the session is not enough on its own: this extension
// would keep offering one on every cookie change, and an off switch the user
// has to keep pressing is not an off switch. Kept here rather than inferred
// from the host's answers so it also holds while the app is closed.
async function isOff() {
  const stored = await chrome.storage.local.get(OFF_KEY);
  return stored[OFF_KEY] === true;
}

function setOff(off) {
  return chrome.storage.local.set({ [OFF_KEY]: off });
}

// Whether the user turned the TikTok session on, kept for the same reason.
// Stored the other way up from YouTube's, because the default is the other way
// up: a profile updating from 1.0.4 goes on exactly as it was -- lending
// YouTube's sign-in if it did, and TikTok's not at all until someone presses
// the switch for it.
async function isTiktokOn() {
  const stored = await chrome.storage.local.get(TIKTOK_KEY);
  return stored[TIKTOK_KEY] === true;
}

function setTiktokOn(on) {
  return chrome.storage.local.set({ [TIKTOK_KEY]: on });
}

// Whether the user turned the "Session on other sites" switch on. Off until
// someone does, as TikTok's is.
async function isOtherOn() {
  const stored = await chrome.storage.local.get(OTHER_KEY);
  return stored[OTHER_KEY] === true;
}

function setOtherOn(on) {
  return chrome.storage.local.set({ [OTHER_KEY]: on });
}

// Any switch, as the rest of this file asks about it. YouTube's being "on"
// means only that the user has not turned it off: whether it lends anything
// still depends on this profile holding the binding, as it always did.
async function isOn(site) {
  if (site === 'youtube') return !(await isOff());
  if (site === OTHER) return isOtherOn();
  const key = SITE_KEYS[site];
  return key ? (await chrome.storage.local.get(key))[key] === true : false;
}

function setOn(site, on) {
  if (site === 'youtube') return setOff(!on);
  if (site === OTHER) return setOtherOn(on);
  return chrome.storage.local.set({ [SITE_KEYS[site]]: on });
}

// The sites whose sessions the app removed on its Connection page, from its
// last answer. Their switches go off here, and stay off until turned on again.
function removedInApp(status, site) {
  return Array.isArray(status?.forgotten) && status.forgotten.includes(site);
}

// Every switch the popup draws: the sites of SITES and the other sites' slot.
const SWITCHES = [...Object.keys(SITES), OTHER];

// The site a message from the popup is about. Anything but a name this file
// knows is YouTube's, the only switch there was before.
function siteIn(message) {
  return typeof message?.site === 'string' && SWITCHES.includes(message.site)
    ? message.site
    : 'youtube';
}

// Whether the host stores `site`'s session. One older than the second site
// says nothing about sites, and stores YouTube's alone.
function hostKeeps(status, site) {
  return site === 'youtube' || (Array.isArray(status?.sites) && status.sites.includes(site));
}

function wireCookie(cookie) {
  const out = {
    domain: cookie.domain,
    name: cookie.name,
    value: cookie.value,
    path: cookie.path,
    secure: cookie.secure,
    httpOnly: cookie.httpOnly,
  };
  // Absent means a session cookie, which the Netscape format the app writes
  // records with an expiry of zero. Sending null would say something different.
  if (typeof cookie.expirationDate === 'number') {
    out.expirationDate = cookie.expirationDate;
  }
  return out;
}

// That site's domain and nothing else. The extension has access to every site
// so it can see what tabs play, but a session it lends is read from the one
// domain that session lives on -- youtube.com for YouTube, tiktok.com for
// TikTok -- and only ever while that site's switch is on.
async function readJar(site) {
  const cookies = [];
  for (const domain of SITES[site].domains) {
    for (const cookie of await chrome.cookies.getAll({ domain })) cookies.push(wireCookie(cookie));
  }
  return { cookies, signedIn: signedIn(site, cookies) };
}

// A signed-in answer for the popup's line, which is only asked for while the
// switch it describes is on. A profile whose cookies cannot be read is, for
// this purpose, signed out.
async function isSignedIn(site) {
  try {
    return (await readJar(site)).signedIn;
  } catch {
    return false;
  }
}

async function sendJar(site, jar, extra = {}) {
  const result = await callHost({
    ...pushHead(site),
    ...extra,
    // Only the other sites' slot names its site, and only when it has one:
    // the empty jar that lets go of it needs no name.
    ...(typeof jar.domain === 'string' ? { domain: jar.domain } : {}),
    ...(await peer()),
    signedIn: jar.signedIn,
    capturedAt: Math.floor(Date.now() / 1000),
    cookies: jar.cookies,
  });
  // A host that cannot read `pushSite` is an app from before the second site,
  // or one put back to it. It will answer the same to every push, and each one
  // starts it, so the switch goes off rather than ask again on every sign-in
  // cookie TikTok writes; turning it on again asks the app first.
  if (!result.ok && result.code === 'malformed' && pushHead(site).type === 'pushSite') {
    await setOn(site, false);
  }
  // Removed in the app: the app kept nothing, and the switch goes off rather
  // than send the jar again on every cookie the site writes.
  if (result.ok && removedInApp(result.status, site)) await setOn(site, false);
  return result;
}

async function push(site, extra = {}) {
  return sendJar(site, await readJar(site), extra);
}

// Tell the app to let go of one site's session and keep the binding: a push
// that says this profile is signed out of the site, which the host answers by
// deleting that site's jar alone. It is what turning one switch off does while
// the other is still on -- Forget would unbind the profile and take both.
function drop(site) {
  return sendJar(site, { cookies: [], signedIn: false });
}

let disabledAskedAt = 0;

// The pushes nobody pressed a button for: a cookie change, the daily alarm,
// the browser starting. Each needs a switch on -- this profile bound, that
// site not turned off here and the link not turned off in the app -- because
// cookies leave the browser only while it is. A profile whose state is not
// known for certain (one connected under 1.0.2, or one the app has switched
// off) is asked first, with a status request that carries no cookies.
//
// `only` narrows it to the sites whose cookies changed. Which sites are on is
// asked first and on its own: a profile with YouTube's switch off may still be
// lending TikTok's, and a profile with neither on costs no helper at all.
//
// The first push after the app is switched off cannot be avoided: nothing
// tells this extension until the host refuses it, which it does without
// keeping anything. Every push after that is held back here.
async function backgroundPush({ fromCookie = false, only = null } = {}) {
  const sites = [];
  for (const site of Object.keys(SITES)) {
    if ((only === null || only.has(site)) && (await isOn(site))) sites.push(site);
  }
  if (sites.length === 0) return;
  const link = await storedLink();
  if (link === 'unbound') return;
  if (link !== 'bound') {
    if (link === 'disabled' && fromCookie) {
      // Held in memory, so a restarted worker asks once more than it needs
      // to; that is the whole cost of not writing it down.
      if (Date.now() - disabledAskedAt < DISABLED_ASK_MS) return;
      disabledAskedAt = Date.now();
    }
    const asked = await callHost({ type: 'status', ...(await peer()) });
    if (!asked.ok || !asked.status?.bound || asked.status.enabled !== true) return;
  }
  for (const site of sites) await push(site);
}

let pushTimer = null;
const pushesDue = new Set();

// A timer does not hold the service worker open, so a torn-down worker can eat
// this one. Three seconds nearly always lands inside the grace period Chrome
// gives a worker after an event, and when it does not, the next cookie change or
// the daily alarm carries the same jar -- nothing is lost, only delayed. The
// sites whose cookies changed in the meantime are gathered, so a burst on one
// site does not send the other's jar along with it.
function schedulePush(site) {
  pushesDue.add(site);
  if (pushTimer !== null) clearTimeout(pushTimer);
  pushTimer = setTimeout(() => {
    pushTimer = null;
    const only = new Set(pushesDue);
    pushesDue.clear();
    void backgroundPush({ fromCookie: true, only });
  }, PUSH_DEBOUNCE_MS);
}

function ensureAlarm() {
  // A session that has not moved in a day is one the app would otherwise let go
  // stale; re-sending the same jar is what keeps it fresh without the user
  // having to think about it.
  chrome.alarms.create(REFRESH_ALARM, { periodInMinutes: 60 * 24 });
}
// </full>

// One record per tab: `{ url, title, sawMedia, items }`. Events for one tab
// arrive interleaved -- a manifest and its first segments land within the same
// millisecond -- so every change to a tab's record waits for the one before
// it. Without the chain two reads see the same list and the second write
// drops the first item.
const chains = new Map();

// Tabs already known to be playing something, so the segment requests that
// arrive every few seconds for as long as a video plays cost a set lookup
// rather than a storage round trip each.
const playing = new Set();

function blankTab() {
  return { url: '', title: '', sawMedia: false, items: [] };
}

// A record once its tab has moved to another page, or a single-page site to a
// new address: what the last one played is not on this one, so only what was
// seen at the new address stays.
function movedTo(record, url, title) {
  return {
    url,
    title,
    sawMedia: false,
    items: record.items.filter((item) => samePage(item.seenOn, url)),
    subtitles: (record.subtitles ?? []).filter((track) => samePage(track.seenOn, url)),
  };
}

async function readTab(tabId) {
  const key = `${TAB_PREFIX}${tabId}`;
  try {
    const stored = await chrome.storage.session.get(key);
    return stored[key] ?? null;
  } catch {
    return null;
  }
}

/**
 * Change a tab's record. `change(record, exists)` returns the new record, or
 * undefined to leave it as it is; the promise resolves to the record after.
 */
function updateTab(tabId, change) {
  const run = (chains.get(tabId) ?? Promise.resolve()).then(async () => {
    const stored = await readTab(tabId);
    const current = stored ?? blankTab();
    const next = await change(structuredClone(current), stored !== null);
    if (!next) {
      rememberListed(tabId, current);
      return current;
    }
    await storeTab(tabId, next);
    rememberListed(tabId, next);
    showCount(tabId, next);
    return next;
  });
  const settled = run.catch(() => null);
  chains.set(tabId, settled);
  void settled.then(() => {
    if (chains.get(tabId) === settled) chains.delete(tabId);
  });
  return settled;
}

// Session storage shares a 10 MB cap across tabs; evict the least-recently-active tab's playlists first.
async function storeTab(tabId, record) {
  const entry = { [`${TAB_PREFIX}${tabId}`]: record };
  for (;;) {
    try {
      await chrome.storage.session.set(entry);
      return;
    } catch (err) {
      if (!/quota/i.test(String(err?.message ?? err)) || !(await dropOldestPlaylists(tabId))) throw err;
    }
  }
}

async function dropOldestPlaylists(keepTabId) {
  const stored = await chrome.storage.session.get(null);
  const keep = `${TAB_PREFIX}${keepTabId}`;
  const lastActive = (record) => Math.max(0, ...record.items.map((item) => item.at ?? 0));
  const oldest = Object.entries(stored)
    .filter(([key, record]) => key.startsWith(TAB_PREFIX) && key !== keep && record?.items?.some((item) => item.text))
    .sort(([, a], [, b]) => lastActive(a) - lastActive(b))[0];
  if (!oldest) return false;
  const [key, record] = oldest;
  for (const item of record.items) delete item.text;
  await chrome.storage.session.set({ [key]: record });
  return true;
}

// Cached (url -> size) per tab so repeated byte-range requests skip reading and cloning stored playlists.
const listed = new Map();

function rememberListed(tabId, record) {
  listed.set(tabId, new Map(record.items.map((item) => [item.url, item.size])));
}

function dropTab(tabId) {
  playing.delete(tabId);
  listed.delete(tabId);
  const run = (chains.get(tabId) ?? Promise.resolve()).then(() =>
    chrome.storage.session.remove([`${TAB_PREFIX}${tabId}`, `${PICK_PREFIX}${tabId}`]),
  );
  const settled = run.catch(() => null);
  chains.set(tabId, settled);
  void settled.then(() => {
    if (chains.get(tabId) === settled) chains.delete(tabId);
  });
}

// A record created by a request rather than by a navigation does not know its
// page yet; the tab does.
async function withPage(tabId, record) {
  if (record.url) return record;
  try {
    const tab = await chrome.tabs.get(tabId);
    record.url = tab.url ?? '';
    record.title = tab.title ?? '';
  } catch {
    // The tab closed between the request and now; the record goes with it.
  }
  return record;
}

// The toolbar badge counts what the popup would list, so a number appears
// when there is something to press and nothing appears when there is not.
function showCount(tabId, record, count = rows(record, []).length) {
  chrome.action.setBadgeText({ tabId, text: count > 0 ? String(count) : '' }).catch(() => {});
}

function notePlaying(tabId) {
  if (playing.has(tabId)) return;
  playing.add(tabId);
  void updateTab(tabId, async (record) => {
    if (record.sawMedia) return undefined;
    record.sawMedia = true;
    return withPage(tabId, record);
  });
}

// The origin of the document that made the request. Chrome names it
// `initiator`; Firefox gives the address of that document as `originUrl`.
function initiatorOf(details) {
  if (typeof details.initiator === 'string') return details.initiator;
  try {
    return typeof details.originUrl === 'string' ? new URL(details.originUrl).origin : '';
  } catch {
    return '';
  }
}

function onHeaders(details) {
  if (details.tabId < 0) return;
  if (details.statusCode < 200 || details.statusCode > 299) return;

  const headers = headerMap(details.responseHeaders);
  const kind = classify({ url: details.url, contentType: headers['content-type'], type: details.type });
  if (!kind) return;
  if (kind === 'segment' || kind === 'noise') {
    notePlaying(details.tabId);
    return;
  }

  const size = sizeFrom(headers, details.statusCode);
  if (tooSmall(kind, size)) return;

  const url = dedupeKey(details.url);
  const listedSize = listed.get(details.tabId)?.get(url);
  if (listedSize !== undefined && (typeof size !== 'number' || listedSize === size)) return;
  void updateTab(details.tabId, async (record) => {
    const known = record.items.find((item) => item.url === url);
    if (known) {
      if (typeof size !== 'number' || known.size === size) return undefined;
      known.size = size;
      return record;
    }
    await withPage(details.tabId, record);
    // A tab on a page this extension may not see, or one that has closed:
    // there is no list for it to go into.
    if (!record.url) return undefined;
    record.items.push({
      id: crypto.randomUUID().slice(0, 8),
      url,
      kind,
      frameId: details.frameId >= 0 ? details.frameId : 0,
      initiator: initiatorOf(details),
      isXhr: details.type === 'xmlhttprequest',
      contentType: headers['content-type'] ?? '',
      size: typeof size === 'number' ? size : null,
      seenOn: record.url,
      at: Date.now(),
    });
    record.items = record.items.slice(-MAX_ITEMS);
    return record;
  });
}

// Runs inside each frame of the page, in the extension's isolated world. It
// has to be self-contained: Chrome serialises the function's source, so
// nothing from this module is in scope when it runs.
function collect() {
  const web = (value) => (typeof value === 'string' && /^https?:/i.test(value) ? value : '');
  const meta = (name) =>
    document.querySelector(`meta[property="${name}"], meta[name="${name}"]`)?.getAttribute('content') ?? '';
  const absolute = (value) => {
    try {
      return value ? new URL(value, location.href).href : '';
    } catch {
      return '';
    }
  };
  const describe = (element, withPoster) => ({
    src: web(element.currentSrc || element.src),
    poster: withPoster ? web(element.poster) : '',
    duration: Number.isFinite(element.duration) ? element.duration : 0,
    width: element.videoWidth || 0,
    height: element.videoHeight || 0,
    drm: element.mediaKeys != null,
  });
  const isTop = window === window.top;
  return {
    href: location.href,
    isTop,
    title: isTop ? document.title : '',
    ogTitle: isTop ? meta('og:title') : '',
    ogImage: isTop ? web(absolute(meta('og:image'))) : '',
    ogUrl: isTop ? web(absolute(meta('og:url'))) : '',
    videos: [...document.querySelectorAll('video')].slice(0, 50).map((video) => describe(video, true)),
    audios: [...document.querySelectorAll('audio')].slice(0, 50).map((audio) => describe(audio, false)),
  };
}

// Also runs inside the page, in the frame that first asked for the manifest,
// so the request carries the Referer, Origin and cookies the player's did.
// `force-cache` lets the browser answer from what the player already fetched
// where it can, so most of these never reach the network at all.
async function fetchText(url, maxBytes, timeoutMs) {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), timeoutMs);
  try {
    const response = await fetch(url, { signal: controller.signal, cache: 'force-cache' });
    if (!response.ok || !response.body) return null;
    const reader = response.body.getReader();
    const parts = [];
    let total = 0;
    let truncated = false;
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      const room = maxBytes - total;
      if (value.byteLength >= room) {
        parts.push(value.subarray(0, room));
        total += room;
        truncated = true;
        controller.abort();
        break;
      }
      parts.push(value);
      total += value.byteLength;
    }
    const bytes = new Uint8Array(total);
    let at = 0;
    for (const part of parts) {
      bytes.set(part, at);
      at += part.byteLength;
    }
    return { text: new TextDecoder().decode(bytes), truncated };
  } catch {
    return null;
  } finally {
    clearTimeout(timer);
  }
}

function withTimeout(promise, ms) {
  let timer;
  const expiry = new Promise((resolve) => {
    timer = setTimeout(() => resolve(undefined), ms);
  });
  return Promise.race([promise, expiry]).finally(() => clearTimeout(timer));
}

async function collectFrames(tabId) {
  try {
    const results = await withTimeout(
      chrome.scripting.executeScript({ target: { tabId, allFrames: true }, func: collect }),
      COLLECT_TIMEOUT_MS,
    );
    return (results ?? [])
      .filter((entry) => entry && entry.result && typeof entry.result === 'object')
      .map((entry) => normaliseFrame(entry.result, entry.frameId));
  } catch {
    // chrome:// pages, the Web Store and frames the browser will not let an
    // extension into. What the requests showed is still worth listing.
    return [];
  }
}

async function readManifest(tabId, item) {
  try {
    const results = await withTimeout(
      chrome.scripting.executeScript({
        target: { tabId, frameIds: [item.frameId] },
        func: fetchText,
        args: [item.url, MANIFEST_MAX_BYTES, MANIFEST_TIMEOUT_MS],
      }),
      MANIFEST_TIMEOUT_MS + 500,
    );
    const fetched = results?.[0]?.result;
    if (!fetched || typeof fetched.text !== 'string') return {};
    const info = item.kind === 'hls' ? parseHls(fetched.text, item.url) : parseDash(fetched.text, item.url);
    if (!info) return {};
    // A media playlist cut short at the size limit has a length that is only
    // the part that was read.
    if (fetched.truncated && info.master === false) info.durationSec = null;
    return info;
  } catch {
    return {};
  }
}

// Manifests are read once per item. A failure is remembered as an empty
// answer rather than retried on every open, because the usual reason is a
// server that will not answer this frame a second time, and retrying would
// keep every popup waiting on the same timeout.
async function readManifests(tabId, items) {
  const wanted = items
    .filter((item) => (item.kind === 'hls' || item.kind === 'dash') && !item.info)
    .slice(-MANIFESTS_PER_SCAN);
  const answers = await Promise.all(
    wanted.map(async (item) => [item.id, await readManifest(tabId, item)]),
  );
  return new Map(answers);
}

async function scan(message) {
  const tabId = message.tabId;
  if (!Number.isInteger(tabId) || tabId < 0) return { ok: false };

  let tab;
  try {
    tab = await chrome.tabs.get(tabId);
  } catch {
    return { ok: false };
  }
  const url = tab.url ?? '';
  const title = tab.title ?? '';

  // A service the app refuses by name is not worth reading the page of, and a
  // page this extension may not see -- the New Tab page, chrome:// pages, the
  // Web Store, for which Chrome gives no address -- has nothing to list.
  const service = protectedService(url);
  if (service || !url) {
    showCount(tabId, null, 0);
    return { ok: true, url, protectedService: service, rows: [] };
  }
  // A site this build lists nothing for says so, rather than read as a page
  // with no video on it.
  if (unlisted(url)) {
    showCount(tabId, null, 0);
    return { ok: true, url, protectedService: null, unlisted: true, rows: [] };
  }

  const { frames, page } = await readPage(tabId, url, title);
  const list = rows(page, frames, { userAgent: navigator.userAgent });
  showCount(tabId, page, list.length);
  return { ok: true, url, protectedService: null, rows: list, picked: await pickOn(tabId, url) };
}

// Shared by the popup's list and the picker's card.
async function readPage(tabId, url, title) {
  // The record counts for this page only if it is this page's: the popup can
  // open before the worker has heard that the tab moved on.
  const onPage = (record) => {
    if (!record) return { ...blankTab(), url, title };
    return samePage(record.url, url) ? record : movedTo(record, url, title);
  };

  const [frames, stored] = await Promise.all([collectFrames(tabId), readTab(tabId)]);
  let record = onPage(stored);

  const infos = await readManifests(tabId, record.items);
  if (infos.size > 0) {
    const attach = (current) => {
      for (const item of current.items) {
        if (infos.has(item.id)) item.info = infos.get(item.id);
      }
      return current;
    };
    // Written back so the badge can hide variants too and the next open does
    // not read the same manifests again; used from memory if that fails.
    const written = await updateTab(tabId, (current, exists) => (exists ? attach(current) : undefined));
    record = written ? onPage(written) : attach(structuredClone(record));
  }

  return { frames, page: { ...record, url, title: title || record.title } };
}

// <full>
// The popup draws every switch from these facts, so every answer to it
// carries all of them, whichever switch was pressed: one press can move the
// others -- a claim empties every jar, the app's own switch covers them all -- and
// a switch drawn only from answers about itself would show what was true two
// presses ago. `linkOff` is the one the old popup never got, which is how a
// session the user had turned off came to be described as "another profile is
// connected".
//
// `signedIn` and `tiktokSignedIn` are only looked up while their switch is on,
// the one state whose line depends on them: with a switch off -- here or in
// the app -- the extension does not read that site's cookies at all, not even
// to count them. The other sites' switch has no such line: which site it
// would read is the page's to say, and it reads nothing until İndir.
async function linkReply(result) {
  const linkOff = await isOff();
  const lending = result.ok && result.status?.bound === true && result.status.enabled === true;
  // TikTok's, Reddit's and X's switches, and whether the browser is signed in
  // to each one that is on.
  const sitesOn = {};
  const sitesSignedIn = {};
  for (const site of LENT_FIRST) {
    sitesOn[site] = await isOn(site);
    sitesSignedIn[site] =
      lending && sitesOn[site] && hostKeeps(result.status, site) ? await isSignedIn(site) : false;
  }
  return {
    result,
    signedIn: lending && !linkOff ? await isSignedIn('youtube') : false,
    linkOff,
    tiktokOn: sitesOn.tiktok,
    tiktokSignedIn: sitesSignedIn.tiktok,
    sitesOn,
    sitesSignedIn,
    otherOn: await isOtherOn(),
  };
}
// </full>

// Whether the app is there and can take a download, which is all the store
// build's popup asks; the full build's also draws its switches from the
// answer, and is the reason it does more than ask.
async function status() {
  let result = await callHost({ type: 'status', ...(await peer()) });
  if (STORE) {
    // A copy updated from an earlier version that lent the app a sign-in
    // lets the app forget it: this one lends nothing, and a sign-in left
    // behind would sit in the app with nobody to refresh it.
    if (result.ok && result.status?.bound) {
      const forgotten = await callHost({ type: 'forget', ...(await peer()) });
      if (forgotten.ok) result = forgotten;
    }
    return { result };
  }
  // <full>
  if (result.ok && result.status?.bound) {
    // An app put back to a version that keeps YouTube's session alone cannot
    // take TikTok's. Its switch goes off now, as the first push it refused
    // would turn it, rather than stay drawn on over a session nobody keeps.
    for (const site of LENT_FIRST) {
      if ((!hostKeeps(result.status, site) || removedInApp(result.status, site)) && (await isOn(site))) {
        await setOn(site, false);
      }
    }
    if (removedInApp(result.status, 'youtube') && !(await isOff())) await setOff(true);
    if (!hostKeeps(result.status, OTHER) && (await isOtherOn())) await setOtherOn(false);
    const on = {};
    for (const site of SWITCHES) on[site] = await isOn(site);
    if (!Object.values(on).some(Boolean)) {
      // Turned off while the app could not be reached: finish the job now
      // that it can, rather than leave a session the user asked to drop.
      const forgotten = await callHost({ type: 'forget', ...(await peer()) });
      if (forgotten.ok) result = forgotten;
    } else if (result.status.enabled) {
      // Status carries nothing and changes nothing. Following it with a push
      // for each switch that is on, when this profile is the bound one, is
      // what heals a link that has gone quiet, every time the popup opens. A
      // switch that is off while the app still holds its site's session was
      // turned off when the app could not be reached; that session goes now,
      // and the other site's stays.
      //
      // The other sites' slot is never pushed from here -- its cookies are
      // read only when İndir is pressed -- but a session it lent is dropped
      // as the others' are once its switch is off.
      const held = {
        youtube: result.status.session,
        tiktok: result.status.tiktokSession,
        reddit: result.status.redditSession,
        x: result.status.xSession,
        threads: result.status.threadsSession,
        [OTHER]: result.status.otherSession,
      };
      for (const site of SWITCHES) {
        let answer = null;
        if (on[site] && site !== OTHER) answer = await push(site);
        else if (!on[site] && (held[site] ?? 'none') !== 'none') answer = await drop(site);
        if (answer?.ok) result = answer;
      }
    }
  }
  return linkReply(result);
  // </full>
}

// <full>
async function connect(message) {
  const site = siteIn(message);
  return site === 'youtube' ? connectYouTube() : connectSite(site);
}

// YouTube's switch, as it has worked since there was one.
async function connectYouTube() {
  // Whether the claim below moves the binding here, from the host's last
  // answer -- the popup asked for one as it opened. A claim that moves it
  // empties every jar the binding held, and this press was for YouTube: a
  // TikTok switch left on from before another profile took over does not come
  // back on with it, just as claiming for TikTok leaves YouTube off.
  const wasBound = (await storedLink()) === 'bound';
  // Clearing the off flag first, so nothing of ours refuses the push below.
  // Claim before the push: a push from an unbound profile is refused, so
  // sending the jar before the binding exists would be handing over cookies
  // the app is about to throw away.
  await setOff(false);
  const claimed = await callHost({ type: 'claim', ...(await peer()) });
  if (!claimed.ok) return linkReply(claimed);
  if (!wasBound) {
    for (const site of LENT_FIRST) await setOn(site, false);
    await setOtherOn(false);
  }
  // Pressed here: a session removed in the app is the user's to lend again.
  const pushed = await push('youtube', { resume: true });
  return linkReply(pushed.ok ? pushed : claimed);
}

// Any other site's switch. The app is asked first, because its answer decides
// what the press alone cannot: whether this app keeps the site's session at
// all, whether its own switch is on, and whether this profile already holds
// the binding or has to claim it.
async function connectSite(site) {
  const asked = await callHost({ type: 'status', ...(await peer()) });
  // An app from before the site, an app switched off, an app not there: the
  // popup's line says which, and the switch stays off rather than wait on
  // pushes that would be refused.
  if (!asked.ok || asked.status?.enabled !== true || !hostKeeps(asked.status, site)) {
    return linkReply(asked);
  }
  await setOn(site, true);
  let answer = asked;
  if (!asked.status.bound) {
    // The press was for one site, so taking the binding for it never starts
    // lending YouTube. When another profile holds the binding, the claim takes
    // it, and the app deletes every session that profile lent -- YouTube's
    // too, since the binding is one -- which is why the popup says another
    // profile is connected before the switch is pressed.
    const wasOff = await isOff();
    await setOff(true);
    answer = await callHost({ type: 'claim', ...(await peer()) });
    if (!answer.ok) {
      await setOn(site, false);
      await setOff(wasOff);
      return linkReply(answer);
    }
    // Nor any other switch left on from before another profile took over:
    // the claim emptied every jar, and only the one pressed comes back on.
    for (const other of SWITCHES) {
      if (other !== site && other !== 'youtube') await setOn(other, false);
    }
  }
  // Turning the other sites' switch on sends nothing: there is no site yet.
  // Its cookies are read when İndir is pressed, for the page it is pressed on.
  if (site === OTHER) return linkReply(answer);
  // Pressed here: a session removed in the app is the user's to lend again.
  const pushed = await push(site, { resume: true });
  return linkReply(pushed.ok ? pushed : answer);
}

async function forget(message) {
  const site = siteIn(message);
  // Set before the app is asked, and even when it cannot be reached: the user
  // asked for this to stop, and an app that is closed or gone is no reason to
  // keep sending. The next popup finishes whatever the app missed.
  await setOn(site, false);
  let othersOn = false;
  for (const other of SWITCHES) {
    if (other !== site && (await isOn(other))) othersOn = true;
  }
  // With another switch still on the binding stays, and only this site's
  // session goes. With all of them off nothing is left to lend, and Forget
  // lets go of the binding and every session, as turning the one switch off
  // always did.
  const result = othersOn ? await drop(site) : await callHost({ type: 'forget', ...(await peer()) });
  return linkReply(result);
}

// Whether pressing İndir on an address of `site`'s would lend the app that
// site's session: its switch on, this profile the bound one, and the browser
// signed in there. The cookies are only read once the switch is known to be on.
async function lends(site) {
  if (!(await isOn(site)) || (await storedLink()) !== 'bound') return false;
  return isSignedIn(site);
}
// </full>

// Hand one row to the app. The popup sends back the row it was given; only
// Contract A's fields go on, checked again here, because the wire format is
// this file's responsibility and not the popup's.
async function download(message) {
  const fields = toPayload(message.payload);
  if (!fields) return { result: { ok: false, code: 'malformed', message: '' } };
  if (message.subtitlesOnly === true) fields.subtitlesOnly = true;
  // <full>
  await lendFor(fields.url);
  await lendOther(fields.pageUrl ?? fields.url);
  await withPlaylists(fields, message.tabId);
  // </full>
  return { result: await callHost({ type: 'download', ...(await peer()), ...fields }) };
}

// <full>
// What a player was answered, kept on the tab's item for that playlist: behind a
// one-use token it cannot be fetched again, and one named like a text file is
// never listed by `onHeaders`. This comes from a page, so it is checked as such.
function keepPlaylist(message, sender) {
  const tabId = sender.tab?.id;
  if (!Number.isInteger(tabId) || typeof message.text !== 'string') return;
  if (message.text.length > PLAYLIST_MAX_CHARS) return;
  const url = dedupeKey(message.url);
  const info = url ? parseHls(message.text, url) : null;
  if (!info) return;

  void updateTab(tabId, async (record) => {
    let item = record.items.find((entry) => entry.url === url);
    if (!item) {
      await withPage(tabId, record);
      if (!record.url) return undefined;
      item = {
        id: crypto.randomUUID().slice(0, 8),
        url,
        kind: 'hls',
        frameId: sender.frameId >= 0 ? sender.frameId : 0,
        initiator: originOfSender(sender),
        isXhr: true,
        contentType: '',
        size: null,
        seenOn: record.url,
        at: Date.now(),
      };
      record.items.push(item);
      record.items = record.items.slice(-MAX_ITEMS);
    }
    item.info = info;
    item.text = message.text;
    forgetOldPlaylists(record);
    return record;
  });
}

function originOfSender(sender) {
  try {
    return sender.origin && sender.origin !== 'null' ? sender.origin : new URL(sender.url).origin;
  } catch {
    return '';
  }
}

// Session storage is shared by every tab. The newest are the ones still playing.
function forgetOldPlaylists(record) {
  let room = PLAYLISTS_MAX_CHARS;
  for (const item of [...record.items].reverse()) {
    if (!item.text) continue;
    room -= item.text.length;
    if (room < 0) delete item.text;
  }
}

// A subtitle track the page's player loaded, kept on the tab. Like a playlist
// it comes from a page, so the app checks it again.
function keepSubtitle(message, sender) {
  const tabId = sender.tab?.id;
  if (!Number.isInteger(tabId) || typeof message.text !== 'string' || typeof message.url !== 'string') return;
  if (message.text.length > SUBTITLE_MAX_CHARS || !/^﻿?WEBVTT/.test(message.text)) return;
  const url = dedupeKey(message.url);
  if (!url) return;
  const short = (value, limit) => (typeof value === 'string' ? value.trim().slice(0, limit) : '');

  void updateTab(tabId, async (record) => {
    await withPage(tabId, record);
    if (!record.url) return undefined;
    const kept = (record.subtitles ?? []).filter((track) => track.url !== url);
    kept.push({
      url,
      text: message.text,
      lang: short(message.lang, 16),
      label: short(message.label, 80),
      seenOn: record.url,
    });
    record.subtitles = kept.slice(-MAX_SUBTITLES);
    return record;
  });
}

// A row's own playlist and those it names, for a row whose player was heard,
// and the subtitles the page loaded.
async function withPlaylists(fields, tabId) {
  if (!Number.isInteger(tabId)) return;
  const record = await readTab(tabId);
  const subtitles = (record?.subtitles ?? []).filter((track) => samePage(track.seenOn, record.url));
  if (subtitles.length > 0) {
    fields.subtitles = subtitles.map(({ url, text, lang, label }) => ({ url, text, lang, label }));
  }
  const row = record?.items.find((item) => item.url === fields.url);
  if (!row?.text) return;
  const named = new Set((row.info?.variants ?? []).map(dedupeKey));
  fields.playlists = record.items
    .filter((item) => item.text && (item === row || named.has(item.url)))
    .map(({ url, text }) => ({ url, text }));
}
// </full>

// <full>
// A handoff never carries cookies: the host leaves it in the app's inbox as
// plain JSON, where a session would sit unencrypted, and a session riding on
// it would reach the app whatever the switch said. What happens instead, for a
// TikTok address with the switch on, is that the jar as it is this moment goes
// just before it. TikTok's is only sent again when the sign-in itself changes,
// so the copy the app holds can be days behind the cookies the page has been
// rewriting since; the app leans on the stored copy the moment TikTok asks the
// download for a sign-in. YouTube's is sent on every change already. Best
// effort: a push that fails holds nothing back, and the download goes ahead.
//
// By the address the app will download, not the page's, because that is what
// the app picks a session by: a TikTok post embedded elsewhere is not lent one.
async function lendFor(url) {
  const site = siteOfUrl(url);
  if (!LENT_FIRST.includes(site) || (await storedLink()) !== 'bound' || !(await isOn(site))) return;
  try {
    await push(site);
  } catch {
    // Cookies that cannot be read this time are what the stored copy is for.
  }
}

// The other sites' switch at work, and the only place it reads a cookie: on
// İndir, for the site of the page İndir was pressed on -- the tab, not the
// address of the stream, which is often some CDN's -- and that site's
// registrable domain alone. The jar goes just before the download, as a
// `pushSite` naming the site, and the app keeps it an hour. A browser signed
// out of the site still sends one, empty, so the app lets go of whatever
// site it held before rather than lend that to this download.
//
// The app lends it by that page or by the address, and never to YouTube or
// TikTok, whose sessions are their own switches'. Best effort, like TikTok's:
// a push that fails holds nothing back.
async function lendOther(pageUrl) {
  const domain = otherSiteOf(pageUrl);
  if (domain === null || (await storedLink()) !== 'bound' || !(await isOtherOn())) return;
  try {
    const cookies = (await chrome.cookies.getAll({ domain })).map(wireCookie);
    await sendJar(OTHER, { domain, cookies, signedIn: cookies.length > 0 });
  } catch {
    // The download still goes ahead, without the sign-in.
  }
}
// </full>

// What the app would make of a row: the title it would save under, its own
// still, and the quality, container and rough size of the file -- read by the
// app's helper with the same analysis and the same plan a download runs, so
// the row promises what the download then delivers.
//
// Asked for when the popup shows a row, which is why the answer is kept: the
// helper runs the download engine to find out, which takes seconds, and the
// same row is usually shown again the next time the popup opens. Only answers
// that asking again would not change are kept -- a preview, "protected", or a
// post shown only to a signed-in viewer -- and none for longer than
// PROBE_TTL_MS, after which a signed address may have expired and a live
// stream ended.
const PROBE_KEY = 'probes';
const PROBE_TTL_MS = 15 * 60 * 1000;
const PROBE_KEEP = 40;
const probing = new Map();
let probeWrites = Promise.resolve();

function shortText(value, limit) {
  return typeof value === 'string' && value.trim() !== '' && value.length <= limit ? value.trim() : null;
}

// The helper is ours, but its answer is about a page, so it is held to the
// same standard as anything else from one before the popup draws it.
function previewOf(raw) {
  if (!raw || typeof raw !== 'object') return null;
  const number = (value) => (typeof value === 'number' && Number.isFinite(value) && value > 0 ? value : null);
  const container = shortText(raw.container, 10);
  return {
    title: cleanTitle(raw.title) || null,
    thumbnail: isHttpUrl(raw.thumbnail) ? raw.thumbnail : null,
    durationSec: number(raw.durationSec),
    qualityLabel: shortText(raw.qualityLabel, 40),
    container: container && /^[a-z0-9]+$/i.test(container) ? container.toLowerCase() : null,
    estimatedBytes: number(raw.estimatedBytes),
    platform: shortText(raw.platform, 40),
    isLive: raw.isLive === true,
    audioOnly: raw.audioOnly === true,
  };
}

async function readProbes() {
  try {
    const stored = await chrome.storage.session.get(PROBE_KEY);
    const probes = stored[PROBE_KEY];
    return probes && typeof probes === 'object' ? probes : {};
  } catch {
    return {};
  }
}

function keepProbe(key, answer) {
  probeWrites = probeWrites
    .then(async () => {
      const probes = await readProbes();
      probes[key] = { at: Date.now(), answer };
      const newest = Object.entries(probes)
        .filter(([, entry]) => Date.now() - entry.at < PROBE_TTL_MS)
        .sort(([, a], [, b]) => b.at - a.at)
        .slice(0, PROBE_KEEP);
      await chrome.storage.session.set({ [PROBE_KEY]: Object.fromEntries(newest) });
    })
    .catch(() => {});
  return probeWrites;
}

async function probe(message) {
  const fields = toPayload(message.payload);
  if (!fields) return { preview: null, protected: false };
  // <full>
  await withPlaylists(fields, message.tabId);
  // </full>
  const answer = await probeAnswer(fields);
  // <full>
  if (answer?.signIn) {
    // A probe never borrows a session, so a post behind a sign-in is answered
    // as one whether or not İndir would lend it. Whether it would is the
    // switch's to say, and the switch can move between two opens of the popup,
    // so it is looked up for every answer rather than kept with one -- by the
    // address, as the download will pick its session.
    const site = siteOfUrl(fields.url);
    return { ...answer, withSession: site !== null && (await lends(site)) };
  }
  // </full>
  return answer;
}

async function probeAnswer(fields) {
  const key = `${fields.kind}:${fields.url}`;

  const kept = (await readProbes())[key];
  if (kept && Date.now() - kept.at < PROBE_TTL_MS) return kept.answer;

  // Two opens of the popup in quick succession ask once.
  if (!probing.has(key)) {
    const asking = (async () => {
      const result = await callHost({ type: 'probe', ...(await peer()), ...fields });
      const answer = {
        preview: result.ok ? previewOf(result.preview) : null,
        protected: !result.ok && result.code === 'protected',
        signIn: !result.ok && result.code === 'signIn',
      };
      if (answer.preview || answer.protected || answer.signIn) await keepProbe(key, answer);
      return answer;
    })().finally(() => probing.delete(key));
    probing.set(key, asking);
  }
  return probing.get(key);
}

// The page picker (picker.js). While a tab has a pick, session storage holds
// its token and, once an element is clicked, the payload the card's İndir
// sends -- worked out here from the frames' reports, never taken from the
// page.
const t = (key) => chrome.i18n.getMessage(key);
let pickWrites = Promise.resolve();

async function readPick(tabId) {
  const key = `${PICK_PREFIX}${tabId}`;
  try {
    const stored = (await chrome.storage.session.get(key))[key];
    return stored && typeof stored.token === 'string' ? stored : null;
  } catch {
    return null;
  }
}

// One change at a time: the card's probe and its İndir can be answered at
// once, and both write.
function changePick(tabId, change) {
  const key = `${PICK_PREFIX}${tabId}`;
  pickWrites = pickWrites
    .then(async () => {
      const next = change(await readPick(tabId));
      if (next === null) await chrome.storage.session.remove(key);
      else if (next) await chrome.storage.session.set({ [key]: next });
    })
    .catch(() => {});
  return pickWrites;
}

// True when a picker in that frame heard it.
async function tellFrames(tabId, message, frameId) {
  try {
    const options = Number.isInteger(frameId) ? { frameId } : undefined;
    return (await chrome.tabs.sendMessage(tabId, message, options)) === true;
  } catch {
    return false;
  }
}

// Runs in each frame once picker.js has: self-contained, as `collect` is.
function startPicker(token) {
  return globalThis.udPicker?.start(token) === true;
}

async function pick(message) {
  const tabId = message.tabId;
  if (!Number.isInteger(tabId) || tabId < 0) return { ok: false };
  let tab;
  try {
    tab = await chrome.tabs.get(tabId);
  } catch {
    return { ok: false };
  }
  const url = tab.url ?? '';
  if (!url || protectedService(url) || unlisted(url)) return { ok: false };

  const token = crypto.randomUUID();
  await changePick(tabId, () => ({ token }));
  try {
    const target = { tabId, allFrames: true };
    await withTimeout(chrome.scripting.executeScript({ target, files: ['picker.js'] }), COLLECT_TIMEOUT_MS);
    const started = await withTimeout(
      chrome.scripting.executeScript({ target, func: startPicker, args: [token] }),
      COLLECT_TIMEOUT_MS,
    );
    if ((started ?? []).some((entry) => entry?.frameId === 0 && entry.result === true)) return { ok: true };
  } catch {
    // The Web Store, the browser's own pages, and frames the browser will not
    // let an extension into.
  }
  await changePick(tabId, (held) => (held?.token === token ? null : undefined));
  return { ok: false };
}

// The card's words, said as the popup says a row's.
function cardOf(status, row) {
  if (status === 'unlisted') {
    return { title: t('unlistedTitle'), meta: t('unlistedBody'), thumbnail: '', canGet: false, probe: false };
  }
  const meta = status === 'ready' ? firstMeta(row.meta, t) : t(status === 'protected' ? 'kindProtected' : 'pickUnavailable');
  return { title: row.title, thumbnail: row.thumbnail, meta, canGet: status === 'ready', probe: status === 'ready' };
}

// The card goes to the top frame, where an iframe cannot clip it; to the
// clicked frame only when the top one has no picker.
async function picked(message, { tabId, frameId, held }) {
  if (held.status) return { ok: false };
  const choice = normalisePick(message.pick, frameId);
  if (!choice) return { ok: false };
  void tellFrames(tabId, { udPick: 'stop', token: held.token });

  let tab;
  try {
    tab = await chrome.tabs.get(tabId);
  } catch {
    return { ok: false };
  }
  const { frames, page } = await readPage(tabId, tab.url ?? '', tab.title ?? '');
  const { status, row } = pickedRow(page, frames, choice, { userAgent: navigator.userAgent });
  await changePick(tabId, (now) =>
    now?.token === held.token
      ? { token: held.token, status, row, payload: row.payload, durationSec: row.durationSec, pageUrl: page.url }
      : undefined,
  );

  if (await openPopup(tab.windowId)) {
    void tellFrames(tabId, { udPick: 'end', token: held.token });
    return { ok: true };
  }
  const word = { udPick: 'card', token: held.token, card: cardOf(status, row) };
  if (!(await tellFrames(tabId, word, 0)) && frameId !== 0) await tellFrames(tabId, word, frameId);
  return { ok: true };
}

// Chrome before 127 will not open it for an extension like this one, nor any
// browser in a window without focus; the card on the page stands in.
async function openPopup(windowId) {
  try {
    await chrome.action.openPopup(Number.isInteger(windowId) ? { windowId } : {});
    return true;
  } catch {
    return false;
  }
}

// Only while the tab is still on the page the pick was made on.
async function pickOn(tabId, url) {
  const held = await readPick(tabId);
  if (!held?.status || !held.row) return null;
  if (!samePage(held.pageUrl, url)) {
    await changePick(tabId, (now) => (now?.token === held.token ? null : undefined));
    return null;
  }
  return { status: held.status, row: held.row };
}

// The right-click menu and the keyboard, for what needs no list to pick from.
const MENU_ITEMS = [
  { id: 'send-link', title: 'menuSendLink', contexts: ['link'] },
  { id: 'send-media', title: 'menuSendMedia', contexts: ['video', 'audio', 'image'] },
  { id: 'send-page', title: 'menuSendPage', contexts: ['page'] },
];

const SEND_RESULT_MS = 3000;

function buildMenu() {
  chrome.contextMenus.removeAll(() => {
    for (const { id, title, contexts } of MENU_ITEMS) {
      chrome.contextMenus.create({ id, title: t(title), contexts });
    }
  });
}

// There is no row to mark, so the toolbar badge says how it went, and then
// goes back to the count.
// One timer a tab: an earlier send's would put the count back over this one's word.
const sendResultTimers = new Map();

async function showSendResult(tabId, word) {
  if (!Number.isInteger(tabId) || tabId < 0) return;
  clearTimeout(sendResultTimers.get(tabId));
  await chrome.action.setBadgeText({ tabId, text: word }).catch(() => {});
  const timer = setTimeout(async () => {
    if (sendResultTimers.get(tabId) === timer) sendResultTimers.delete(tabId);
    const record = await readTab(tabId);
    showCount(tabId, record, record ? undefined : 0);
  }, SEND_RESULT_MS);
  sendResultTimers.set(tabId, timer);
}

// The page as the popup would offer it: the video its player is playing,
// where there is one, rather than an address the app cannot read it from.
async function pagePayload(tab) {
  if (!Number.isInteger(tab?.id) || !tab.url) return contextPayload({ menuItemId: 'send-page' }, tab);
  const { frames, page } = await readPage(tab.id, tab.url, tab.title ?? '');
  return pageChoice(rows(page, frames, { userAgent: navigator.userAgent }))
    ?? contextPayload({ menuItemId: 'send-page' }, tab);
}

async function sendFromBrowser(payload, tab) {
  if (!payload || unlisted(payload.url) || protectedService(payload.url)) {
    await showSendResult(tab?.id, '!');
    return;
  }
  const reply = await download({ payload, tabId: tab?.id });
  await showSendResult(tab?.id, problemOf(reply?.result ?? null) ? '!' : '✓');
}

// The popup's × on a pick.
async function forgetPick(message) {
  const tabId = message.tabId;
  if (!Number.isInteger(tabId) || tabId < 0) return { ok: false };
  const held = await readPick(tabId);
  if (held?.status) {
    await changePick(tabId, (now) => (now?.token === held.token ? null : undefined));
    void tellFrames(tabId, { udPick: 'end', token: held.token });
  }
  return { ok: true };
}

// The card's Pick again: the new pick's start clears the card.
function pickAgain(_message, { tabId }) {
  return pick({ tabId });
}

// As the popup's `apply`: the app's title and still also go with İndir.
async function pickProbe(_message, { tabId, held }) {
  if (held.status !== 'ready' || !held.payload) return {};
  const answer = await probe({ payload: held.payload, tabId });
  if (answer?.protected) {
    await changePick(tabId, (now) => (now?.token === held.token ? { ...now, status: 'protected' } : undefined));
    return { meta: t('kindProtected'), canGet: false };
  }
  // <full>
  if (answer?.signIn) return { meta: t(answer.withSession ? 'rowWithSession' : 'rowSignIn') };
  // </full>
  const preview = answer?.preview;
  if (!preview) return {};
  await changePick(tabId, (now) => {
    if (now?.token !== held.token || !now.payload) return undefined;
    const payload = { ...now.payload };
    if (preview.title) payload.title = preview.title;
    if (preview.thumbnail) payload.thumbnail = preview.thumbnail;
    return { ...now, payload };
  });
  return {
    title: preview.title,
    thumbnail: preview.thumbnail,
    meta: detailMeta(preview, held, t, { withLength: true }) || null,
  };
}

async function pickGet(_message, { tabId, held }) {
  if (held.status !== 'ready' || !held.payload) return { sent: false, notice: t('pickUnavailable') };
  // Sent stays sent, as in the popup.
  if (held.sent) return { sent: true };
  const reply = await download({ payload: held.payload, tabId });
  const result = reply?.result ?? null;
  if (result?.ok) {
    await changePick(tabId, (now) => (now?.token === held.token ? { ...now, sent: true } : undefined));
    return { sent: true };
  }
  return { sent: false, notice: t(NOTICES[problemOf(result) ?? 'unreachable'].text) };
}

async function pickEnd(_message, { tabId, held }) {
  await changePick(tabId, (now) => (now?.token === held.token ? null : undefined));
  void tellFrames(tabId, { udPick: 'end', token: held.token });
  return { ok: true };
}

// What a picker may ask, and only about the pick it was started for.
const PAGE_ACTIONS = { picked, pickProbe, pickGet, pickEnd, pickAgain };

async function fromPage(action, message, sender) {
  const tabId = sender.tab?.id;
  if (!Number.isInteger(tabId)) return null;
  const held = await readPick(tabId);
  if (!held || typeof message.token !== 'string' || message.token !== held.token) return null;
  const frameId = Number.isInteger(sender.frameId) && sender.frameId >= 0 ? sender.frameId : 0;
  return PAGE_ACTIONS[action](message, { tabId, frameId, held });
}

const ACTIONS = {
  scan,
  status,
  download,
  probe,
  pick,
  forgetPick,
  // <full>
  connect,
  forget,
  // </full>
};

chrome.webRequest.onHeadersReceived.addListener(
  onHeaders,
  { urls: ['<all_urls>'], types: ['media', 'xmlhttprequest', 'other', 'object'] },
  ['responseHeaders'],
);

chrome.tabs.onUpdated.addListener((tabId, change, tab) => {
  // A page this extension may not see -- the New Tab page, chrome:// pages,
  // the Web Store -- arrives with neither its address nor its title, which
  // Chrome leaves out for an extension without the `tabs` permission. So no
  // address changes; the tab has still moved on, and what was recorded
  // belongs to the page before.
  if (tab.url === undefined) {
    if (change.status === 'loading') dropTab(tabId);
    return;
  }
  const loaded = change.status === 'complete';
  if (change.url === undefined && change.title === undefined && !loaded) return;
  if (change.url !== undefined) playing.delete(tabId);
  void updateTab(tabId, (record, exists) => {
    // A tab that has never played anything has nothing to keep up to date,
    // but a count the popup put on it while it was open belongs to the page
    // it was counted on.
    if (!exists) {
      if (change.url !== undefined) showCount(tabId, null, 0);
      return undefined;
    }
    if (change.url !== undefined && !samePage(change.url, record.url)) {
      return movedTo(record, change.url, tab.title ?? '');
    }
    const title = tab.title ?? record.title;
    const url = change.url ?? record.url;
    if (title === record.title && url === record.url) {
      // Chrome clears a tab's badge whenever a new document loads in it, and
      // a reload of the same address changes nothing here that would draw it
      // again, so it is put back once the page has loaded.
      if (loaded) showCount(tabId, record);
      return undefined;
    }
    return { ...record, url, title };
  });
});

chrome.tabs.onRemoved.addListener((tabId) => dropTab(tabId));

// Prerendering and instant pages swap one tab for another under the same
// window position; what was recorded for the hidden one is not what is shown.
chrome.tabs.onReplaced.addListener((_added, removed) => dropTab(removed));

chrome.contextMenus.onClicked.addListener(async (info, tab) => {
  const payload = info.menuItemId === 'send-page' ? await pagePayload(tab) : contextPayload(info, tab);
  void sendFromBrowser(payload, tab);
});

// Firefox can leave the tab out, and it is the one in front.
chrome.commands.onCommand.addListener(async (command, tab) => {
  if (command !== 'send-page') return;
  const [active] = tab ? [tab] : await chrome.tabs.query({ active: true, currentWindow: true });
  void sendFromBrowser(await pagePayload(active), active);
});

chrome.runtime.onInstalled.addListener((details) => {
  buildMenu();
  // <full>
  ensureAlarm();
  // </full>
  // Opening the page ourselves is the whole reason this design needs no pairing
  // code: the first thing the user sees is the instructions, rather than a
  // toolbar icon Chrome has already hidden behind the puzzle-piece button. Only
  // on a fresh install -- an update is not a moment anyone asked to be taught.
  if (details.reason === 'install') {
    // <full>
    // A new install is a new profile id that no app has bound, so the cookie
    // listener has nothing to ask about until a switch is turned on.
    void chrome.storage.local.set({ [LINK_KEY]: 'unbound' });
    // </full>
    chrome.tabs.create({ url: chrome.runtime.getURL('welcome.html') });
  } else if (details.reason === 'update') {
    // 1.0.2 kept the host's last answer here. Nothing reads it any more, and
    // what this extension stores is meant to be exactly what the privacy
    // policy lists.
    void chrome.storage.local.remove('lastResult').catch(() => {});
    if (STORE) void retireSessions();
  }
});

// A store copy updated from an earlier version that lent the app a sign-in
// lets the app forget it, and keeps none of the switches' state: it has no
// switches.
async function retireSessions() {
  if ((await storedLink()) === 'bound') await callHost({ type: 'forget', ...(await peer()) });
  await chrome.storage.local.remove([OFF_KEY, ...Object.values(SITE_KEYS), OTHER_KEY, LINK_KEY]).catch(() => {});
}

// <full>
const RELOADED_KEY = 'reloadedFor';

// An unpacked copy loaded from the app's folder picks up an updated app's
// files by reloading; a browser reads that folder only when it starts the
// extension. A store or Firefox install is never 'development' and is left
// to its own updates.
async function reloadIfUpdated(status) {
  try {
    const onDisk = status?.extensionOnDisk;
    if (typeof onDisk !== 'string') return;
    const own = await chrome.management.getSelf();
    if (own.installType !== 'development') return;
    const tried = (await chrome.storage.local.get(RELOADED_KEY))[RELOADED_KEY];
    const busy = tabsListMedia(await chrome.storage.session.get(null), TAB_PREFIX);
    const target = reloadFor(chrome.runtime.getManifest().version, onDisk, tried, busy);
    if (target === null) return;
    await chrome.storage.local.set({ [RELOADED_KEY]: target });
    chrome.runtime.reload();
  } catch {
    // Without management or storage it stays as it is, to be reloaded by hand.
  }
}

chrome.runtime.onStartup.addListener(() => {
  ensureAlarm();
  void backgroundPush();
});

chrome.alarms.onAlarm.addListener((alarm) => {
  if (alarm.name === REFRESH_ALARM) void backgroundPush();
});

// With access to every site this fires for every cookie the browser writes, so
// the test is the first thing it does: only the cookies of a site whose session
// can be lent are a reason to send it again, and of TikTok's only the sign-in's
// own. Whether that site's switch is on is the push's to ask, once the burst a
// sign-in writes has settled.
chrome.cookies.onChanged.addListener((change) => {
  const site = siteOfDomain(change.cookie.domain);
  if (site === null || !worthPushing(site, change.cookie.name)) return;
  schedulePush(site);
});
// </full>

// Only this extension's own pages may ask for anything, and only by name. A
// page in a tab never can. The picker may ask PAGE_ACTIONS, and only with its
// tab's pick token, which the page cannot read. The playlist relay may leave
// a playlist on its own tab and is told nothing back. Anything else from a tab,
// or from anywhere else, goes unanswered.
chrome.runtime.onMessage.addListener((message, sender, respond) => {
  if (sender.id !== chrome.runtime.id) return false;
  const action = message?.action;
  if (typeof action !== 'string') return false;
  if (sender.tab !== undefined) {
    // <full>
    if (action === 'playlist') {
      keepPlaylist(message, sender);
      return false;
    }
    if (action === 'subtitle') {
      keepSubtitle(message, sender);
      return false;
    }
    // </full>
    if (!Object.hasOwn(PAGE_ACTIONS, action)) return false;
    fromPage(action, message, sender).then(respond, () => respond(null));
    return true;
  }
  if (!Object.hasOwn(ACTIONS, action)) return false;
  ACTIONS[action](message).then(respond, () => respond(null));
  return true;
});

// The badge in the app's accent, dark ink on the bright orange as in the
// app's dark theme, where it reads at 8:1.
chrome.action.setBadgeBackgroundColor({ color: '#ff8a4c' }).catch(() => {});
chrome.action.setBadgeTextColor({ color: '#1d0e05' }).catch(() => {});
