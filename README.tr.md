<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/assets/hero-tr-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="docs/assets/hero-tr-light.svg">
    <img src="docs/assets/hero-tr-dark.svg" width="860" alt="Universal Media Downloader+">
  </picture>
</p>

<p align="center">
  <a href="https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_x64-setup.exe"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/dl-windows-tr-dark.svg"><source media="(prefers-color-scheme: light)" srcset="docs/assets/dl-windows-tr-light.svg"><img src="docs/assets/dl-windows-tr-dark.svg" width="196" alt="Windows için indir"></picture></a>
  <a href="https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_android_arm64.apk"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/dl-android-tr-dark.svg"><source media="(prefers-color-scheme: light)" srcset="docs/assets/dl-android-tr-light.svg"><img src="docs/assets/dl-android-tr-dark.svg" width="196" alt="Android için indir"></picture></a>
  <a href="https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_x86_64.pkg.tar.zst"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/dl-arch-tr-dark.svg"><source media="(prefers-color-scheme: light)" srcset="docs/assets/dl-arch-tr-light.svg"><img src="docs/assets/dl-arch-tr-dark.svg" width="196" alt="Arch Linux için indir"></picture></a>
  <a href="#tarayici-eklentisi"><picture><source media="(prefers-color-scheme: dark)" srcset="docs/assets/dl-extension-tr-dark.svg"><source media="(prefers-color-scheme: light)" srcset="docs/assets/dl-extension-tr-light.svg"><img src="docs/assets/dl-extension-tr-dark.svg" width="196" alt="Tarayıcı eklentisi"></picture></a>
</p>

<p align="center">
  <a href="https://github.com/zearkreast/UMD-plus/releases/latest"><img alt="Son sürüm" src="https://img.shields.io/github/v/release/zearkreast/UMD-plus?style=flat-square&label=s%C3%BCr%C3%BCm&color=ff6e34"></a>
  <a href="LICENSE"><img alt="GPL-3.0 Lisansı" src="https://img.shields.io/badge/lisans-GPL--3.0-3c3c40?style=flat-square"></a>
  <a href="README.md"><img alt="English" src="https://img.shields.io/badge/English-README.md-3c3c40?style=flat-square"></a>
</p>

<p align="center">
  <img src="docs/screens/tr/home.png" width="860" alt="UMD+ ana sayfası">
</p>

## Neler yapar?

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Video, ses ve galeriler</h3>
      <ul>
        <li><b>Yalnızca gerçek kaliteler:</b> Bağlantının gerçekten sunduğu çözünürlük, süre ve akışları gösterir — 720p bir videoda sahte 4K seçeneği çıkmaz.</li>
        <li><b>Oynatma listeleri, kanallar ve abonelikler:</b> Listeleri saniyeler içinde açar, istediğin videoları seçip <code>{platform}/{creator}/{title}</code> klasörlerine ayırır ve yeni yüklemeleri otomatik kontrol eder.</li>
        <li><b>Akıllı parçalı indirme:</b> 2 bağlantıyla başlar, hız arttıkça bağlantıları otomatik ikiye katlar; duraklatma, devam ettirme ve kopan bağlantıyı bekleme destekler.</li>
        <li><b>Fotoğraflar ve profiller:</b> Instagram gönderi/karuselleri, Instagram profil videoları (hesabın kısıtlanmaması için bilinçli olarak yavaş okunur), X, TikTok fotoğraf gönderileri, Reddit galerileri ve Pinterest pinleri tam boyutta iner.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <h3>Spotify, şarkı sözleri ve altyazı</h3>
      <ul>
        <li><b>ISRC ile şarkı eşleştirme:</b> Tüm Spotify albüm ve çalma listelerini YouTube Music'te ISRC koduyla eşleştirir; kapak, sanatçılar, albüm ve parça bilgilerini yazar. Yanlış eşleşmede <b>Bu değil</b> ile başka kayıt seçilebilir.</li>
        <li><b>Zamanlı şarkı sözleri:</b> Hesap veya anahtar gerektirmeyen <a href="https://lrclib.net">LRCLIB</a> veritabanından sözleri çekip dosyanın içine gömer ya da yanına <code>.lrc</code> olarak kaydeder.</li>
        <li><b>Altyazı sitelerinde arama:</b> Film ve diziler için OpenSubtitles ve SubDL'de arama yapar (kendi ücretsiz API anahtarınızla), ayrıca web oynatıcıların <code>.ass</code>, <code>.srt</code> ve <code>.vtt</code> altyazılarını otomatik yakalar.</li>
        <li><b>SponsorBlock ve bölümler:</b> İsteğe bağlı olarak YouTube videolarındaki sponsorlu kısımları keser veya videoyu bölümlerine göre ayrı dosyalara böler.</li>
      </ul>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Kes, birleştir ve dönüştür</h3>
      <ul>
        <li><b>Dalga formu ve kare editörü:</b> Video ve ses kliplerini dalga formu ile kare şeridi üzerinde kesip birleştirin.</li>
        <li><b>Akıllı dönüştürme:</b> Video, ses ve görselleri yaygın biçimler arasında gerekmedikçe yeniden kodlamadan dönüştürür.</li>
        <li><b>Hedef dosya boyutu:</b> Mesajlaşma uygulamaları için bir videoyu belirlediğiniz MB sınırının altına sığdırır.</li>
      </ul>
    </td>
    <td width="50%" valign="top">
      <h3>Tarayıcı eklentisi ve telefona aktarım</h3>
      <ul>
        <li><b>Sayfadan yakalama (Windows):</b> Mozilla imzalı Firefox ve Chromium eklentisi, yalnızca oynatıcı içinde çalışan HLS/DASH akışlarını doğrudan sekmeden yakalar (<code>Alt+Shift+S</code>).</li>
        <li><b>QR ile telefona oturum:</b> Tarayıcı oturumlarını Android uygulamasına yalnızca yerel Wi-Fi üzerinden ve <code>ChaCha20-Poly1305</code> ile şifrelenmiş olarak aktarır — internet veya sunucu kullanmaz.</li>
        <li><b>Ayağa dolanmaz:</b> Toplam hız sınırı, zamanlanmış indirme saatleri, Android'de yalnızca Wi-Fi bekleme, tekrar indirme uyarısı ve kuyruk bitince uyku/kapanma.</li>
      </ul>
    </td>
  </tr>
</table>

<table>
  <tr>
    <td width="50%"><img src="docs/screens/tr/playlist.png" alt="Spotify albümünden şarkı seçimi"></td>
    <td width="50%"><img src="docs/screens/tr/downloads.png" alt="İndirmeler, Geçmiş ve Abonelikler ekranı"></td>
  </tr>
  <tr>
    <td align="center"><sub>Oynatma listesinden veya Spotify albümünden seçim</sub></td>
    <td align="center"><sub>Aktif kuyruk, Geçmiş ve Abonelikler</sub></td>
  </tr>
  <tr>
    <td width="50%"><img src="docs/screens/tr/editor.png" alt="Düzenle ve Dönüştür ekranı"></td>
    <td width="50%" align="center"><img src="docs/screens/tr/phone.png" width="210" alt="Android üzerinde UMD+"></td>
  </tr>
  <tr>
    <td align="center"><sub>Klipleri tek ekranda kes, birleştir veya dönüştür</sub></td>
    <td align="center"><sub>Paylaş menüsü destekli Android uygulaması</sub></td>
  </tr>
</table>

## Hangi dosya bana göre?

| Cihazın | İndireceğin dosya |
| --- | --- |
| **Windows 10 / 11** | [`UMD-Plus_x64-setup.exe`](https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_x64-setup.exe) |
| **Android telefon** (neredeyse hepsi) | [`UMD-Plus_android_arm64.apk`](https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_android_arm64.apk) |
| Eski, 32 bit Android telefon | [`UMD-Plus_android_armv7.apk`](https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_android_armv7.apk) |
| **Arch Linux, CachyOS, EndeavourOS, Manjaro** | [`UMD-Plus_x86_64.pkg.tar.zst`](https://github.com/zearkreast/UMD-plus/releases/latest/download/UMD-Plus_x86_64.pkg.tar.zst) |
| **Chrome, Edge, Brave, Opera, Vivaldi** eklentisi | [`extension-full.zip`](https://github.com/zearkreast/UMD-plus/releases/latest/download/extension-full.zip) |
| **Firefox** eklentisi | [`extension-firefox.xpi`](https://github.com/zearkreast/UMD-plus/releases/latest/download/extension-firefox.xpi) (Mozilla imzalı; kendini günceller) veya [Firefox Eklentileri](https://addons.mozilla.org/firefox/addon/connector@umdplus.app/) |

Bağlantılar her zaman en güncel sürüme gider. Yönetilen kurulumlar için MSI, x86_64 Android ve `SHA256SUMS.txt` dosyası [sürümler sayfasındadır](https://github.com/zearkreast/UMD-plus/releases/latest).

## Kurulum

<details>
<summary><b>Windows</b></summary>

1. `UMD-Plus_x64-setup.exe` dosyasını indirip açın.
2. Mavi bir "Windows bilgisayarınızı korudu" penceresi çıkarsa **Ek bilgi**'ye, sonra **Yine de çalıştır**'a basın. Kurulum dosyası kod imzalı olmadığı için bu uyarı çıkar.
3. Kurulum bitince UMD+ açılır. Yönetici izni gerekmez.

Önceki bir sürümün üzerine kurulduğunda ayarlarınız ve geçmişiniz korunur. Bundan sonraki güncellemeleri arka planda indirip GitHub'daki SHA-256 özetiyle doğrular ve aktif indirme yokken kurar.
</details>

<details>
<summary><b>Android</b></summary>

<img src="docs/screens/tr/phone.png" width="200" align="right" alt="Telefonda UMD+">

1. Telefonun tarayıcısında `UMD-Plus_android_arm64.apk` dosyasını indirin.
2. İndirilen dosyaya dokunun. Android bu kaynaktan yükleme izni isterse izin verin.
3. **Yükle**'ye basın.

Android 7.0 veya daha yenisi gerekir. Eski **Universal Downloader** uygulaması kuruluysa paket adı aynı, imzası farklı olduğu için önce onu kaldırın.

Başka bir uygulamadaki videoyu indirmek için **Paylaş**'a basıp UMD+'yı seçin. İndirmeler `Download/Universal Downloader` klasörüne kaydedilir.
<br clear="right">
</details>

<details>
<summary><b>Arch Linux ve türevleri</b></summary>

Paketi indirip bulunduğu klasörde kurun:

```bash
sudo pacman -U ./UMD-Plus_x86_64.pkg.tar.zst
```

yt-dlp ve FFmpeg dağıtımınızdan gelir. YouTube için `deno` paketini de ekleyin:

```bash
sudo pacman -S deno
```

Paket imzasızdır ve kendini güncellemez; yeni sürümü aynı komutla üzerine kurabilirsiniz.
</details>

<details>
<summary id="tarayici-eklentisi"><b>Tarayıcı eklentisi</b></summary>

Eklenti, sekmede oynayan videoyu uygulamaya gönderir. Şimdilik yalnızca Windows'ta çalışır.

1. `extension-full.zip` dosyasını kalıcı bir klasöre açın.
2. Tarayıcıda eklentiler sayfasını açın (`chrome://extensions`, `edge://extensions` veya `brave://extensions`).
3. **Geliştirici modu**'nu açın, **Paketlenmemiş öğe yükle**'ye basıp klasörü seçin.

Firefox için [Firefox Eklentileri](https://addons.mozilla.org/firefox/addon/connector@umdplus.app/) sayfasından kurabilir ya da `extension-firefox.xpi` dosyasını Firefox penceresine sürükleyebilirsiniz. Mozilla imzalıdır ve kendini günceller.
</details>

## Gizlilik ve dürüst sınırlar

Hesap yok, reklam yok, analitik yok, telemetri yok. Bağlantı çözümleme doğrudan cihazınızda çalışır; uygulama yalnızca indirdiğiniz siteye ve araç/güncelleme kontrolü için GitHub'a bağlanır.

İsteğe bağlı üçüncü taraf servisler (siz açmadıkça kapalıdır):
- **SponsorBlock:** Kesilecek bölümleri sormak için YouTube video kimliğini [SponsorBlock](https://sponsor.ajay.app)'a gönderir.
- **Şarkı sözleri:** Parça adı, sanatçı ve süreyle [LRCLIB](https://lrclib.net) üzerinden söz arar.
- **Altyazı arama:** Girdiğiniz ücretsiz API anahtarlarıyla OpenSubtitles ve/veya SubDL'de arama yapar.

**Bilinçli olarak yapmadıkları:** DRM kırma, ödeme duvarı veya oturum aşma ve sahte filigran kaldırma içermez. Site filigransız bir sürüm sunuyorsa o sürüm seçilebilir.

## Geliştiriciler ve lisans

Tauri 2, React 19, TypeScript ve Rust ile geliştirilmiştir. Mimari, derleme ve test detayları için [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md), sürüm akışı için [`docs/RELEASING.md`](docs/RELEASING.md) belgelerine bakabilirsiniz.

Melih'in MIT lisanslı [unsalable/downloader](https://github.com/unsalable/downloader) projesi üzerine kurulmuştur ([`LICENSE-MIT`](LICENSE-MIT)). UMD+, [GNU Genel Kamu Lisansı sürüm 3 (GPL-3.0)](LICENSE) ile yayımlanır.
