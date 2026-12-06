<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/hero-light.svg">
    <img src="docs/assets/hero-dark.svg" width="860" alt="Universal Media Downloader+">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_x64-setup.exe"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/dl-windows-dark.svg"><source media="(prefers-color-scheme: light)" srcset="docs/assets/dl-windows-light.svg"><img src="docs/assets/dl-windows-dark.svg" width="196" alt="Download for Windows"></picture></a>
  <a href="https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_android_arm64.apk"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/dl-android-dark.svg"><source media="(prefers-color-scheme: light)" srcset="docs/assets/dl-android-light.svg"><img src="docs/assets/dl-android-dark.svg" width="196" alt="Download for Android"></picture></a>
  <a href="https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_x86_64.pkg.tar.zst"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/dl-arch-dark.svg"><source media="(prefers-color-scheme: light)" srcset="docs/assets/dl-arch-light.svg"><img src="docs/assets/dl-arch-dark.svg" width="196" alt="Download for Arch Linux"></picture></a>
  <a href="#browser-extension"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/dl-extension-dark.svg"><source media="(prefers-color-scheme: light)" srcset="docs/assets/dl-extension-light.svg"><img src="docs/assets/dl-extension-dark.svg" width="196" alt="Browser extension"></picture></a>
</p>

<p align="center">
  <a href="https://github.com/zearkreast/UMD-plus/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/zearkreast/UMD-plus?style=flat-square&label=release&color=ff6e34"></a>
  <a href="LICENSE"><img alt="GPL-3.0 License" src="https://img.shields.io/badge/license-GPL--3.0-3c3c40?style=flat-square"></a>
  <a href="README.tr.md"><img alt="Türkçe" src="https://img.shields.io/badge/T%C3%BCrk%C3%A7e-README.tr.md-3c3c40?style=flat-square"></a>
</p>

<p align="center">
  <img src="docs/screens/home.png" width="860" alt="UMD+ with a video ready to download">
</p>

## What it does

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Video, sound &amp; galleries</h3>
      <ul>
        <li><b>Real qualities only:</b> shows what a link actually offers (title, creator, length and real streams) — never a fake 4K option for a 720p video.</li>
        <li><b>Playlists, channels &amp; subscriptions:</b> open lists in seconds, pick items, sort into <code>{platform}/{creator}/{title}</code> folders, and auto-check channels for new uploads.</li>
        <li><b>Adaptive split downloads:</b> starts on 2 connections and doubles automatically while speed climbs, with pause, resume and dropped-connection recovery.</li>
        <li><b>Photos &amp; profiles:</b> full-size Instagram posts/carousels, Instagram account videos (paced slowly on purpose), X, TikTok photo posts, Reddit galleries and Pinterest pins.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <h3>Spotify, lyrics &amp; subtitles</h3>
      <ul>
        <li><b>ISRC song matching:</b> full Spotify playlists and albums matched on YouTube Music by ISRC, with cover art, artists, album, disc/track and a <b>Not this one</b> picker if a match is off.</li>
        <li><b>Synced song lyrics:</b> fetches lyrics from <a href="https://lrclib.net">LRCLIB</a> (no account or key needed) and embeds them or saves a timed <code>.lrc</code> beside the track.</li>
        <li><b>Subtitle site search:</b> look up film and episode subtitles on OpenSubtitles and SubDL (with your own free API key), or capture page subtitles (<code>.ass</code>, <code>.srt</code>, <code>.vtt</code>) automatically.</li>
        <li><b>SponsorBlock &amp; chapters:</b> optionally cut sponsored YouTube segments or split a video by its chapters into separate files.</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Cut, join &amp; convert</h3>
      <ul>
        <li><b>Waveform &amp; frame editor:</b> trim and join video or audio clips against a waveform and a strip of frames.</li>
        <li><b>Smart conversion:</b> converts video, audio and images between common formats without re-encoding when codecs already fit.</li>
        <li><b>Fit a target size:</b> compress a video to stay under a megabyte limit for messaging apps.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <h3>Browser link &amp; phone sync</h3>
      <ul>
        <li><b>Player-bound streams (Windows):</b> the Firefox (Mozilla-signed) and Chromium extension captures expiring HLS/DASH streams directly from what the tab is playing (<code>Alt+Shift+S</code>).</li>
        <li><b>Send to phone via QR:</b> lend browser sessions to the Android app over your local Wi-Fi, encrypted with <code>ChaCha20-Poly1305</code> — nothing touches the internet or any server.</li>
        <li><b>Stays out of the way:</b> global speed limits, scheduled hours, Wi-Fi-only mode on Android, duplicate detection and post-queue close, sleep or shutdown.</li>
      </ul>
    </td>
  </tr>
</table>

<table>
  <tr>
    <td width="50%"><img src="docs/screens/playlist.png" alt="Picking tracks from a Spotify album"></td>
    <td width="50%"><img src="docs/screens/downloads.png" alt="Downloads, History and Subscriptions"></td>
  </tr>
  <tr>
    <td align="center"><sub>Pick songs from a playlist or Spotify album</sub></td>
    <td align="center"><sub>Active queue, History and Subscriptions</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screens/editor.png" alt="Edit and Convert screen"></td>
    <td width="50%" align="center"><img src="docs/screens/phone.png" width="210" alt="UMD+ on Android"></td>
  </tr>
  <tr>
    <td align="center"><sub>Edit clips or convert formats in one place</sub></td>
    <td align="center"><sub>Android app with Share sheet support</sub></td>
  </tr>
</table>

## Which file do I need?

| Your device | Download |
| --- | --- |
| **Windows 10 / 11** | [`UMD-Plus_x64-setup.exe`](https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_x64-setup.exe) |
| **Android phone** (almost every phone) | [`UMD-Plus_android_arm64.apk`](https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_android_arm64.apk) |
| Older 32-bit Android phone | [`UMD-Plus_android_armv7.apk`](https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_android_armv7.apk) |
| **Arch Linux, CachyOS, EndeavourOS, Manjaro** | [`UMD-Plus_x86_64.pkg.tar.zst`](https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_x86_64.pkg.tar.zst) |
| **Chrome, Edge, Brave, Opera, Vivaldi** extension | [`extension-full.zip`](https://github.com/zearkreast/UMD-plus/releases/latest/download/extension-full.zip) |
| **Firefox** extension | [`extension-firefox.xpi`](https://github.com/zearkreast/UMD-plus/releases/latest/download/extension-firefox.xpi) (signed by Mozilla; updates itself) or [Firefox Add-ons](https://addons.mozilla.org/firefox/addon/connector@umdplus.app/) |

The links always point at the newest build. Everything else, including an MSI
for managed installs, x86_64 Android and `SHA256SUMS.txt`, is on the
[releases page](https://github.com/zearkreast/UMD-plus/releases/latest).

## Install

<details>
<summary><b>Windows</b></summary>

1. Download `UMD-Plus_x64-setup.exe` and open it.
2. If a blue "Windows protected your PC" window appears, press **More info**, then **Run anyway**. It appears because the installer is not code-signed.
3. UMD+ opens when the installer finishes. No administrator rights are needed.

Installing over an earlier copy keeps your settings and history, and a copy
under the old name, Universal Downloader, is replaced. From then on the app
updates itself: it fetches the new installer in the background, checks it
against the checksum GitHub publishes, and installs it when nothing is
downloading.
</details>

<details>
<summary><b>Android</b></summary>

<img src="docs/screens/phone.png" width="200" align="right" alt="UMD+ on a phone">

1. On the phone, download `UMD-Plus_android_arm64.apk`.
2. Tap the downloaded file. If Android asks about installing from this source, allow it.
3. Tap **Install**.

Android 7.0 or newer. If the upstream **Universal Downloader** app is
installed, uninstall it first: it has the same package name and a different
signature, so Android will not install this one over it.

To download from another app, press its **Share** button and pick UMD+.
Downloads land in `Download/Universal Downloader`. When a new version is out,
the app offers it as it opens.
<br clear="right">
</details>

<details>
<summary><b>Arch Linux and derivatives</b></summary>

Download the package, then install it from the folder it is in:

```bash
sudo pacman -U ./UMD-Plus_x86_64.pkg.tar.zst
```

yt-dlp and FFmpeg come with it from your distribution. For YouTube, add Deno:

```bash
sudo pacman -S deno
```

The package is unsigned, so pacman takes it from a file rather than a link. It
does not update itself: install a newer package the same way.
</details>

<details>
<summary id="browser-extension"><b>Browser extension</b></summary>

The extension sends what a tab is playing to the app. It works with the
Windows app, for now.

1. Unzip `extension-full.zip` into a folder you keep.
2. Open the extensions page: `chrome://extensions`, `edge://extensions` or `brave://extensions`.
3. Turn on **Developer mode**, press **Load unpacked** and pick the folder.

To update it, unzip the new file into the same folder and press **Reload** on
the extensions page. The desktop app also keeps this folder current itself:
Settings › Connection shows where it is.

For Firefox, install it from [Firefox Add-ons](https://addons.mozilla.org/firefox/addon/connector@umdplus.app/), or drag
`extension-firefox.xpi` onto a Firefox window, or choose
**Install Add-on From File** under the gear on `about:addons`. It is signed by
Mozilla, so it stays installed, and Firefox fetches each newer version itself.
</details>

## Download from a page

Some videos cannot be downloaded from their link, because the player's stream
address expires at once or answers only that player. Use the extension for these:

1. Open the page and play the video for a few seconds, at the quality you want.
2. Press the extension's icon, then **Get** on the video's row.
3. The app opens with the video. Check the options and start the download.

Keep the tab open until the download starts. Only the quality the player
loaded can be downloaded.

## Sites

YouTube, Spotify, TikTok, Instagram, X, Reddit, Facebook, Twitch, Pinterest,
Vimeo, Dailymotion and SoundCloud, plus direct media files and most pages that
publish their media. A song shared from Spotify is matched by ISRC to the same
recording on YouTube Music.

Whether a link yields anything is up to the site: some keep parts of their
catalogue behind a sign-in, and the app says so plainly rather than pretending.

**What it deliberately does not do:** it contains no DRM circumvention, no
paywall or sign-in bypass and no watermark removal. Where a site offers a
version without a watermark, that one can be chosen.

## Privacy

No account, no ads, no analytics, no telemetry. Links are read by tools
running on your computer, and the app talks only to the site you are
downloading from and to GitHub, to fetch its tools and to check for updates.
When a phone's own DNS cannot find a site, the app asks Cloudflare's or
Google's public resolver for that one host name.

Optional features that contact third-party services (all off until you enable them):
- **SponsorBlock:** sends the YouTube video ID to [SponsorBlock](https://sponsor.ajay.app) to ask which parts to cut.
- **Song lyrics:** queries [LRCLIB](https://lrclib.net) for lyrics using track title, artist and duration.
- **Subtitle search:** queries OpenSubtitles and/or SubDL using the free API keys you enter.

The browser extension sends nothing off your computer. What it reads is listed
in [`extension/PRIVACY.md`](extension/PRIVACY.md). Send to phone moves the
sessions it lent to the phone app only when you scan its code, straight over
your own network and encrypted with a key that is only in that code; nothing
goes through the internet or any server.

## For developers

Made with Tauri 2, React 19, TypeScript and Rust.

```text
src/            the interface (React, TypeScript): screens in pages/, parts in components/
src-tauri/      the core (Rust): reading links, downloading, FFmpeg, the browser link,
                and the Android project in gen/android/
extension/      the browser extension: what ships in src/, its tests, its store listing
scripts/        tools for working on it: previews, packing, generators, release notes
packaging/      the Arch Linux package
docs/           for developers and releases, screenshots, vector assets, release notes
.github/        the release workflow and the release page's template
```

[`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) covers the architecture, building,
tests and where the app keeps its files.
[`docs/RELEASING.md`](docs/RELEASING.md) covers the release workflow.
[`scripts/README.md`](scripts/README.md) lists the tools, and
[`extension/README.md`](extension/README.md) explains the extension.

## Credits and licences

Built on [unsalable/downloader](https://github.com/unsalable/downloader) by
Melih, which is under the MIT License; its notice is kept in
[`LICENSE-MIT`](LICENSE-MIT). UMD+ is released under the
[GNU General Public License, version 3](LICENSE).

Third-party licences are listed in the app's About screen. Inter is used under
the SIL Open Font License. The phone's intro film uses
[Remotion](https://www.remotion.dev/license), which is free for individuals,
non-profits and companies of up to three people; a larger company building this
app needs a Remotion company licence.
