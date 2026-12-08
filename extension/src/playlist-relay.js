// The other half of page-playlists.js, in the extension's isolated world: that
// script can see the playlists and cannot reach the worker, and this one is
// the other way round.

document.addEventListener('universal-downloader-playlist', (event) => {
  let found;
  try {
    found = JSON.parse(event.detail);
  } catch {
    return;
  }
  chrome.runtime.sendMessage({ action: 'playlist', url: found?.url, text: found?.text }).catch(() => {});
});

document.addEventListener('universal-downloader-subtitle', (event) => {
  let found;
  try {
    found = JSON.parse(event.detail);
  } catch {
    return;
  }
  chrome.runtime
    .sendMessage({ action: 'subtitle', url: found?.url, text: found?.text, lang: found?.lang, label: found?.label })
    .catch(() => {});
});
