// The popup: what this tab is playing, and a button to hand each one to the
// app -- or, beside its heading, one to pick the video, sound or picture on
// the page itself (picker.js).
// <full>
//
// And the session switches -- YouTube's on YouTube's own pages, TikTok's on
// TikTok's, each anywhere while it is on, and the other sites' one always.
// The store build has none of them (edition.js).
// </full>
//
// It holds no state worth keeping and talks to no one but the service worker,
// which owns the native messaging channel -- so the popup closing halfway
// through an exchange, which it does the moment the app takes focus, cannot
// leave one in progress.
//
// Everything a page supplied (titles, image addresses) is untrusted. It goes
// into the DOM as text through textContent, and images load only from http
// and https addresses; nothing here assigns HTML.

import { NOTICES, detailMeta, firstMeta, problemOf } from './describe.js';
import { displayHost, isHttpUrl, protectedService, unlisted } from './media.js';
// <full>
import { LENT_FIRST, onSite, onYouTube } from './sessions.js';
// </full>

const t = (key) => chrome.i18n.getMessage(key);
const el = (id) => document.getElementById(id);

const SVG = 'http://www.w3.org/2000/svg';

// Long enough to register as "it is doing something", short enough that a
// helper which answers at once does not look slow.
const MIN_SENDING_MS = 300;

// Each detail costs the app's helper a run of the download engine, so only the
// rows at the top are asked about, and two at a time.
const PROBE_ROWS = 4;
const PROBE_PARALLEL = 2;

let problem = null;
let tabId = null;

// <full>
// Whether this popup opened over one of YouTube's or TikTok's pages. Each
// site's switch is offered there and only there, whatever state it is in: a
// switch that is on keeps working everywhere, and the site is where to go to
// turn it off. The other sites' switch is always in view.
let onYouTubeTab = false;
// The sites of LENT_FIRST whose own page this popup opened over.
const onSiteTab = {};
// </full>

function showProblem(next) {
  problem = next;
  const notice = NOTICES[next];
  el('notice').hidden = !notice;
  if (notice) {
    el('noticeText').textContent = t(notice.text);
    el('noticeAction').hidden = !notice.retry;
  }
  // Every button would fail the same way the check just did.
  for (const button of document.querySelectorAll('.get:not([data-state])')) {
    button.disabled = problem !== null;
  }
}

function glyph(paths, viewBox = '0 0 24 24') {
  const svg = document.createElementNS(SVG, 'svg');
  svg.setAttribute('viewBox', viewBox);
  svg.setAttribute('aria-hidden', 'true');
  for (const attrs of paths) {
    const path = document.createElementNS(SVG, 'path');
    for (const [name, value] of Object.entries(attrs)) path.setAttribute(name, value);
    svg.append(path);
  }
  return svg;
}

const playGlyph = () => glyph([{ d: 'M8 5.5v13l10.5-6.5z', fill: 'currentColor' }]);
const checkGlyph = () =>
  glyph([
    {
      d: 'm5 12.5 4.5 4.5L19 7.5',
      fill: 'none',
      stroke: 'currentColor',
      'stroke-width': '2.25',
      'stroke-linecap': 'round',
      'stroke-linejoin': 'round',
    },
  ]);
const subtitlesGlyph = () =>
  glyph([
    {
      d: 'M4 6.5A1.5 1.5 0 0 1 5.5 5h13A1.5 1.5 0 0 1 20 6.5v11a1.5 1.5 0 0 1-1.5 1.5h-13A1.5 1.5 0 0 1 4 17.5z',
      fill: 'none',
      stroke: 'currentColor',
      'stroke-width': '1.75',
    },
    {
      d: 'M10.5 10.2a2 2 0 1 0 0 3.6M16.5 10.2a2 2 0 1 0 0 3.6',
      fill: 'none',
      stroke: 'currentColor',
      'stroke-width': '1.75',
      'stroke-linecap': 'round',
    },
  ]);
const closeGlyph = () =>
  glyph([{ d: 'M6 6l12 12M18 6 6 18', fill: 'none', stroke: 'currentColor', 'stroke-width': '2.25', 'stroke-linecap': 'round' }]);

// A picture over the play tile. A new one is laid over the old only once it
// has loaded, so a sharper still replacing a blurry one never flashes the tile
// in between, and one that fails to load leaves whatever was there.
function showPicture(box, src) {
  if (!isHttpUrl(src) || box.dataset.src === src) return;
  box.dataset.src = src;
  const img = document.createElement('img');
  img.alt = '';
  img.decoding = 'async';
  img.referrerPolicy = 'no-referrer';
  img.addEventListener('load', () => {
    if (box.dataset.src !== src) {
      img.remove();
      return;
    }
    img.classList.add('loaded');
    for (const old of box.querySelectorAll('img')) if (old !== img) old.remove();
  });
  img.addEventListener('error', () => img.remove());
  img.src = src;
  box.append(img);
}

function pictureBox(className, src) {
  const box = document.createElement('div');
  box.className = className;
  box.append(playGlyph());
  showPicture(box, src);
  return box;
}

function line(className, text, id) {
  const p = document.createElement('p');
  p.className = className;
  p.textContent = text;
  if (id) p.id = id;
  return p;
}

async function send(button, row, extra = {}) {
  button.disabled = true;
  button.dataset.state = 'sending';
  const started = Date.now();
  const reply = await ask('download', { payload: row.payload, tabId, ...extra });
  const wait = MIN_SENDING_MS - (Date.now() - started);
  if (wait > 0) await new Promise((resolve) => setTimeout(resolve, wait));

  const result = reply?.result ?? null;
  if (result?.ok) {
    // Sent stays sent: the app already has it open, and a second press would
    // only open it again.
    // In a row of the list the check says it alone -- the word would take the
    // room the row's details need -- and the word is still its name.
    button.dataset.state = 'sent';
    button.setAttribute('aria-label', t('btnSent'));
    if (button.closest('.row')) {
      button.title = t('btnSent');
      button.replaceChildren(checkGlyph());
    } else {
      const label = document.createElement('span');
      label.textContent = t('btnSent');
      button.replaceChildren(checkGlyph(), label);
    }
    showProblem(null);
    return;
  }
  delete button.dataset.state;
  button.disabled = false;
  showProblem(problemOf(result) ?? 'unreachable');
}

function downloadButton(row, describedBy) {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'get';
  button.textContent = t('btnDownload');
  button.setAttribute('aria-describedby', describedBy);
  button.disabled = problem !== null;
  button.addEventListener('click', () => send(button, row));
  return button;
}

// Subtitles and not the video, for a video the app found some on: it opens
// set to fetch only them, the language still the user's to change. In a row
// the glyph says it alone, as the check does once sent.
function subtitlesButton(row, describedBy, labelled) {
  const button = document.createElement('button');
  button.type = 'button';
  button.className = 'get subs';
  button.title = t('btnSubtitlesTitle');
  button.setAttribute('aria-label', t('btnSubtitlesTitle'));
  button.setAttribute('aria-describedby', describedBy);
  button.append(subtitlesGlyph());
  if (labelled) {
    const label = document.createElement('span');
    label.textContent = t('btnSubtitles');
    button.append(label);
  }
  button.disabled = problem !== null;
  button.addEventListener('click', () => send(button, row, { subtitlesOnly: true }));
  return button;
}

function offerSubtitles(item) {
  if (!item.button || item.subtitles) return;
  item.subtitles = subtitlesButton(item.row, item.title.id, item.feature);
  if (item.feature && !item.button.parentElement.classList.contains('actions')) {
    const actions = document.createElement('div');
    actions.className = 'actions';
    item.button.replaceWith(actions);
    actions.append(item.subtitles, item.button);
    return;
  }
  item.button.before(item.subtitles);
}

// One row on the screen and the nodes the app's answer will change.
function drawn(row, node, picture, title, meta, button, feature = false) {
  return { row, node, picture, title, meta, button, feature };
}

function rowNode(row, index) {
  const node = document.createElement('div');
  node.className = 'row';

  const text = document.createElement('div');
  text.className = 'text';
  const titleId = `row-${index}`;
  const title = line('title', row.title, titleId);
  const meta = line('meta', row.protected ? t('kindProtected') : firstMeta(row.meta, t));
  text.append(title, meta);
  const picture = pictureBox('thumb', row.thumbnail);
  node.append(picture, text);

  // A protected row has nothing to press; its meta line says why.
  const button = row.protected ? null : downloadButton(row, titleId);
  if (button) node.append(button);
  return drawn(row, node, picture, title, meta, button);
}

// The page is one video: shown the way the app shows one, its still large
// above its title, and the button across the card's width.
function featureNode(row) {
  const node = document.createElement('div');
  node.className = 'feature';
  const picture = pictureBox('poster', row.thumbnail);
  const title = line('title', row.title, 'row-0');
  const meta = line('meta', row.protected ? t('kindProtected') : firstMeta(row.meta, t));
  const text = document.createElement('div');
  text.className = 'text';
  text.append(title, meta);
  node.append(picture, text);
  const button = row.protected ? null : downloadButton(row, 'row-0');
  if (button) node.append(button);
  return drawn(row, node, picture, title, meta, button, true);
}

// Before the app has said anything.
function pickMeta(status, row) {
  if (status === 'ready') return firstMeta(row.meta, t);
  if (status === 'unlisted') return t('unlistedBody');
  return t(status === 'protected' ? 'kindProtected' : 'pickUnavailable');
}

// The pick the popup opened itself to show, as the feature card.
function pickNode({ status, row }, onDismiss) {
  const node = document.createElement('div');
  node.className = 'feature picked';
  const picture = pictureBox('poster', row.thumbnail);
  const title = line('title', status === 'unlisted' ? t('unlistedTitle') : row.title, 'row-0');
  const meta = line('meta', pickMeta(status, row));
  const dismiss = document.createElement('button');
  dismiss.type = 'button';
  dismiss.className = 'dismiss';
  dismiss.title = t('pickClose');
  dismiss.setAttribute('aria-label', t('pickClose'));
  dismiss.append(closeGlyph());
  dismiss.addEventListener('click', onDismiss);
  const text = document.createElement('div');
  text.className = 'text';
  text.append(title, meta, dismiss);

  const actions = document.createElement('div');
  actions.className = 'actions';
  const again = document.createElement('button');
  again.type = 'button';
  again.className = 'again';
  again.textContent = t('btnPickAgain');
  again.addEventListener('click', () => startPick(again));
  actions.append(again);
  const button = status === 'ready' ? downloadButton(row, 'row-0') : null;
  if (button) actions.append(button);

  node.append(picture, text, actions);
  return drawn(row, node, picture, title, meta, button, true);
}

function emptyNode(titleKey, bodyKey) {
  const box = document.createElement('div');
  box.className = 'empty';
  box.append(line('title', t(titleKey)), line('meta', t(bodyKey)));
  return box;
}

// The app's answer, laid into a row. Its title and still go into what İndir
// sends as well, so the download is named and pictured in the app the moment
// it arrives rather than when it finishes.
function apply(item, answer) {
  item.meta.classList.remove('pending');
  const { row } = item;
  if (answer?.protected) {
    item.button?.remove();
    item.meta.textContent = t('kindProtected');
    return;
  }
  // <full>
  // A post the site shows only to a signed-in viewer has no details to give a
  // probe, which never lends a session. İndir stays: whether it gets the post
  // is what this line says. The store build, which lends no session, leaves
  // the row as the page described it.
  if (answer?.signIn) {
    item.meta.textContent = t(answer.withSession ? 'rowWithSession' : 'rowSignIn');
    return;
  }
  // </full>
  const preview = answer?.preview;
  if (!preview) {
    item.meta.textContent = firstMeta(row.meta, t);
    return;
  }
  if (preview.title) {
    item.title.textContent = preview.title;
    row.payload.title = preview.title;
  }
  if (preview.thumbnail) {
    showPicture(item.picture, preview.thumbnail);
    row.payload.thumbnail = preview.thumbnail;
  }
  item.meta.textContent = detailMeta(preview, row, t, { withLength: item.feature }) || firstMeta(row.meta, t);
  if (preview.hasSubtitles && !preview.audioOnly) offerSubtitles(item);
}

// Ask about the rows at the top, a couple at a time, and fill each in as its
// answer comes. Until then its meta line is a quiet placeholder, as the app
// draws one while it reads a link.
async function describe(items) {
  const wanted = items.filter((item) => !item.row.protected).slice(0, PROBE_ROWS);
  for (const item of wanted) item.meta.classList.add('pending');
  const queue = [...wanted];
  const worker = async () => {
    for (let item = queue.shift(); item; item = queue.shift()) {
      apply(item, await ask('probe', { payload: item.row.payload, tabId }));
    }
  };
  await Promise.all(Array.from({ length: PROBE_PARALLEL }, worker));
}

function renderList(reply) {
  const list = el('list');
  list.classList.remove('single');
  let items = [];
  if (reply?.picked) {
    list.classList.add('single');
    const item = pickNode(reply.picked, async () => {
      await ask('forgetPick', { tabId });
      renderList({ ...reply, picked: null });
    });
    if (reply.picked.status === 'ready') items = [item];
    list.replaceChildren(item.node);
  } else if (reply?.protectedService) {
    list.replaceChildren(emptyNode('protectedTitle', 'protectedBody'));
  } else if (reply?.unlisted) {
    list.replaceChildren(emptyNode('unlistedTitle', 'unlistedBody'));
  } else if (Array.isArray(reply?.rows) && reply.rows.length === 1) {
    list.classList.add('single');
    items = [featureNode(reply.rows[0])];
    list.replaceChildren(items[0].node);
  } else if (Array.isArray(reply?.rows) && reply.rows.length > 1) {
    items = reply.rows.map(rowNode);
    list.replaceChildren(...items.map((item) => item.node));
  } else {
    list.replaceChildren(emptyNode('emptyTitle', 'emptyBody'));
  }
  list.hidden = false;
  if (items.length > 0) void describe(items);
}

// <full>
// YouTube's switch is on when this profile holds the binding and the user has
// not turned it off; the line under the title says what that means right now.
function renderLink(reply) {
  const result = reply?.result;
  const status = result?.ok ? result.status : null;
  let on = false;
  let usable = true;
  let key = 'linkOffHint';

  if (!status) {
    usable = false;
  } else if (!status.enabled) {
    usable = false;
    key = 'linkDisabled';
  } else if (reply.linkOff) {
    key = 'linkOffHint';
  } else if (!status.bound) {
    key = status.boundBrowser ? 'linkOther' : 'linkOffHint';
  } else {
    on = true;
    key = !reply.signedIn ? 'linkSignedOut' : status.session === 'fresh' ? 'linkOn' : 'linkStale';
  }

  el('youtubeRow').hidden = !onYouTubeTab;
  const toggle = el('linkSwitch');
  toggle.setAttribute('aria-checked', String(on));
  toggle.disabled = !usable;
  el('linkLine').textContent = t(key);
}

// TikTok's switch, drawn as YouTube's is, with two differences. It needs an
// app that keeps a TikTok session, which one from before it does not. And its
// line names another profile's binding whatever the switch says, because
// turning it on here takes that binding over, and the app then deletes every
// session the other profile lent -- worth knowing before the press, not after.
//
// Reddit's, X's and Threads' are drawn the same way. Each row shows on its own site's
// pages, and on any page while its switch is on, so it can be turned off there.
function renderSite(site, reply) {
  const result = reply?.result;
  const status = result?.ok ? result.status : null;
  const turnedOn = reply?.sitesOn?.[site] === true;
  el(`${site}Row`).hidden = !onSiteTab[site] && !turnedOn;
  let on = false;
  let usable = true;
  let key = `${site}OffHint`;

  if (!status) {
    usable = false;
  } else if (!status.enabled) {
    usable = false;
    key = 'linkDisabled';
  } else if (!Array.isArray(status.sites) || !status.sites.includes(site)) {
    usable = false;
    key = 'noticeUpdate';
  } else if (!status.bound) {
    key = status.boundBrowser ? 'linkOther' : `${site}OffHint`;
  } else if (turnedOn) {
    on = true;
    key = !reply.sitesSignedIn?.[site]
      ? `${site}SignedOut`
      : status[`${site}Session`] === 'fresh'
        ? `${site}On`
        : 'linkStale';
  }

  const toggle = el(`${site}Switch`);
  toggle.setAttribute('aria-checked', String(on));
  toggle.disabled = !usable;
  el(`${site}Line`).textContent = t(key);
}

// The other sites' switch, drawn as TikTok's is: it needs an app that keeps
// an other-site session, and its line names another profile's binding before
// the press that would take it over. On, it says what İndir will do, since
// nothing is read or held until then; off, what it is for.
function renderOther(reply) {
  const result = reply?.result;
  const status = result?.ok ? result.status : null;
  const turnedOn = reply?.otherOn === true;
  let on = false;
  let usable = true;
  let key = 'otherOffHint';

  if (!status) {
    usable = false;
  } else if (!status.enabled) {
    usable = false;
    key = 'linkDisabled';
  } else if (!Array.isArray(status.sites) || !status.sites.includes('other')) {
    usable = false;
    key = 'noticeUpdate';
  } else if (!status.bound) {
    key = status.boundBrowser ? 'linkOther' : 'otherOffHint';
  } else if (turnedOn) {
    on = true;
    key = 'otherOn';
  }

  const toggle = el('otherSwitch');
  toggle.setAttribute('aria-checked', String(on));
  toggle.disabled = !usable;
  el('otherLine').textContent = t(key);
}

// Every answer carries every switch's facts, and any press can move the
// others -- a claim empties every jar -- so all are drawn from each one.
function renderSessions(reply) {
  renderLink(reply);
  for (const site of LENT_FIRST) renderSite(site, reply);
  renderOther(reply);
}
// </full>

// The worker's answer, or null when there was none to be had.
async function ask(action, fields = {}) {
  try {
    return await chrome.runtime.sendMessage({ action, ...fields });
  } catch {
    return null;
  }
}

async function checkApp() {
  const reply = await ask('status');
  showProblem(problemOf(reply?.result));
  // <full>
  renderSessions(reply);
  // </full>
}

// <full>
const SWITCHES = {
  youtube: 'linkSwitch',
  tiktok: 'tiktokSwitch',
  reddit: 'redditSwitch',
  x: 'xSwitch',
  threads: 'threadsSwitch',
  other: 'otherSwitch',
};

for (const [site, id] of Object.entries(SWITCHES)) {
  el(id).addEventListener('click', async () => {
    const toggle = el(id);
    const turningOn = toggle.getAttribute('aria-checked') !== 'true';
    // The knob moves at once; the answer then sets it where it really is.
    // No switch takes a press meanwhile: they share one binding, and a
    // second press would be decided on what the first has not finished.
    toggle.setAttribute('aria-checked', String(turningOn));
    for (const other of Object.values(SWITCHES)) el(other).disabled = true;
    const reply = await ask(turningOn ? 'connect' : 'forget', { site });
    if (reply?.result?.ok) {
      showProblem(problemOf(reply.result));
      renderSessions(reply);
    } else {
      // A refusal carries no status to draw the switches from; asking again
      // does, and says whether the app is gone or only its setting is off.
      await checkApp();
    }
  });
}
// </full>

el('noticeAction').textContent = t('btnRetry');
el('noticeAction').addEventListener('click', () => checkApp());

el('pick').setAttribute('aria-label', t('btnPick'));

// The popup closes only once the picker runs, so a page that refuses one can
// say so here.
async function startPick(button) {
  button.disabled = true;
  el('pickNotice').hidden = true;
  const reply = await ask('pick', { tabId });
  if (reply?.ok) {
    window.close();
    return;
  }
  button.disabled = false;
  el('pickNoticeText').textContent = t('pickFailed');
  el('pickNotice').hidden = false;
}

function offerPick(tab) {
  const button = el('pick');
  const url = tab?.url;
  button.hidden = !Number.isInteger(tab?.id) || !isHttpUrl(url) || Boolean(protectedService(url)) || unlisted(url);
  if (!button.hidden) button.addEventListener('click', () => startPick(button));
}

async function start() {
  let tab = null;
  try {
    [tab] = await chrome.tabs.query({ active: true, currentWindow: true });
  } catch {
    // No tab to speak of, as on a browser's own pages; the list says so.
  }
  tabId = Number.isInteger(tab?.id) ? tab.id : null;
  const host = displayHost(tab?.url);
  el('host').textContent = host;
  el('host').hidden = host === '';
  offerPick(tab);
  // <full>
  // Shown before the app answers, so the card does not grow under the pointer.
  onYouTubeTab = onYouTube(tab?.url);
  el('youtubeRow').hidden = !onYouTubeTab;
  for (const site of LENT_FIRST) {
    onSiteTab[site] = onSite(site, tab?.url);
    el(`${site}Row`).hidden = !onSiteTab[site];
  }
  // </full>

  void checkApp();
  const reply = Number.isInteger(tab?.id) ? await ask('scan', { tabId: tab.id }) : null;
  renderList(reply);
}

void start();
