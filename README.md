<div align="center">

# Wink

**A tiny dynamic island for Windows.** One small pill at the top of your screen that shows what is playing,
catches your notifications, remembers what you copied, holds your files, and blinks at you in between.

[![release](https://img.shields.io/github/v/release/sahandmarami/wink?label=release&color=555)](https://github.com/sahandmarami/wink/releases/latest)
[![downloads](https://img.shields.io/github/downloads/sahandmarami/wink/total?label=downloads&color=555)](https://github.com/sahandmarami/wink/releases)
[![build](https://img.shields.io/github/actions/workflow/status/sahandmarami/wink/build.yml?branch=main&label=build)](https://github.com/sahandmarami/wink/actions/workflows/build.yml)
![size](https://img.shields.io/badge/size-~3%20MB-555)
[![license](https://img.shields.io/badge/license-MIT-555)](LICENSE)

[![Windows installer](https://img.shields.io/badge/WINDOWS-INSTALLER-0a7cd6?style=for-the-badge)](https://github.com/sahandmarami/wink/releases/latest/download/Wink-Setup.exe)
[![Windows portable exe](https://img.shields.io/badge/WINDOWS-PORTABLE%20.EXE-1f2328?style=for-the-badge)](https://github.com/sahandmarami/wink/releases/latest/download/Wink-Portable.exe)
[![Windows zip](https://img.shields.io/badge/WINDOWS-.ZIP-1f2328?style=for-the-badge)](https://github.com/sahandmarami/wink/releases/latest/download/Wink-Windows.zip)

[فارسی](#فارسی)

<img src="docs/hero.jpg" width="860" alt="Wink resting at the top of the desktop">

</div>

## What it does

- **Now playing.** Title, artist, cover, controls and a scrubber for whatever is playing on the system. Films and fullscreen games are left alone.
- **Themes that move.** Liquid skins that drift at rest and flood with colour on the beat (or stay calm, if you switch that off). In **Venom** the pill itself turns to black goo.
- **Notifications in one line.** Click to open that chat. While you are using the pill they wait beside it instead of taking it over.
- **One hover away.** Screenshot, text grab, clipboard history, quick note, passwords, timer, notifications, settings.
- **Smart copy.** A copied link can be opened, a sum gets its answer, a date its twin in the other calendar (Gregorian ⇄ Shamsi), a colour its swatch.
- **File shelf.** Drop files on the pill; up to five sit there side by side until you drag them out again.
- **Timer.** Stays in sight while it runs, even over a fullscreen app.
- **Settings inside the island.** No extra windows.

On its first start Wink says hello and shows a list of everything it can do; it stays in the settings under *What Wink can do*. A click on a row tries the thing itself.
And also:

- **Quick notes.** `Ctrl+Alt+N` from anywhere, type one line, Enter. A time in the line (`call Ali in 20m`, `at 18:30 gym`, «۱۰ دقیقه دیگه چای») turns it into a reminder.
- **Passwords.** Generate one, confirm, and it asks which site and which e-mail it is for. Stored encrypted with your Windows account (DPAPI); copies clear themselves from the clipboard after 30 seconds.
- **Text grab.** `Ctrl+Alt+T`, drag a box, and the text in it is on your clipboard. English is read by Windows' own OCR; Persian by a bundled Tesseract. Nothing leaves your machine.
- **Clipboard history** with images and pins.
- **Small signs.** A dot while the microphone or camera is in use, a line when the internet or a VPN goes up or down, Bluetooth devices and the charger.
- **Updates itself.** New releases are downloaded, checked against the project's signing key, and installed with one click.

## Wink Phone (Android companion)

A messenger-style Android app (`android/`, download `Wink-Phone.apk` from the latest release) that chats with
the 📱 panel on the island: texts, photos, videos and files, both ways.

- **Same Wi-Fi:** the phone talks straight to Wink (TCP 47821, UDP 47822 for discovery; the installer allows
  them for the local subnet only). Streams at network speed, no size limit.
- **Anywhere else:** your own Bale bot (the one the Relay panel uses) carries it. Every item is AES-256-GCM
  encrypted, cut into ≤18 MB chunks and uploaded in parallel; an encrypted pointer in the bot's description /
  short description tells the other side. Chunk messages are deleted after the receiver confirms.
- **Pairing:** open the 📱 panel, scan its QR with the app. Nothing to type.
- Received files land in `Downloads\Wink Phone` on the PC and `Downloads/Wink` on the phone.

## Install

Download **[Wink-Setup.exe](https://github.com/sahandmarami/wink/releases/latest/download/Wink-Setup.exe)** and run it.
It installs for the current user only (no administrator prompt) and starts with Windows; both can be changed in the settings.

Windows 10 or 11 with the WebView2 runtime (already part of Windows 11 and of current Windows 10).

The installer is not code-signed, so Windows SmartScreen may ask once whether to run it.

## Privacy

Wink makes no network requests except checking this repository for a new release (which can be switched off).
Notifications, clipboard contents, notes and passwords stay on your computer.

## Build it yourself

```
cd src-tauri
cargo build --release
```

The result is a single `wink.exe` (about 5 MB). The installer is `installer/island.nsi` (NSIS).
Every push is built by [GitHub Actions](.github/workflows/build.yml); a tag `vX.Y.Z` publishes a release.

## Platforms

Windows today. A Linux version is being worked on; the backend talks to Windows directly for almost everything
(notifications, media session, clipboard, the click-through window), so it is a port, not a rebuild.

## License

[MIT](LICENSE). Bundles tesseract.js and Tesseract's Persian data (Apache 2.0).

---

<div dir="rtl">

## فارسی

**Wink یک جزیرهٔ کوچک و زنده برای ویندوز است.** یک قرص کوچک بالای صفحه که آهنگ در حال پخش را نشان می‌دهد،
نوتیفیکیشن‌ها را می‌گیرد، چیزهایی که کپی کرده‌ای یادش می‌ماند، فایل‌هایت را نگه می‌دارد و بین این کارها پلک می‌زند.

### امکانات

- **پخش موزیک:** نام آهنگ، خواننده، کاور، دکمه‌های کنترل و نوار جلو و عقب بردن. با فیلم و بازی تمام‌صفحه کاری ندارد.
- **تم‌های متحرک:** کموهای مایع که آرام حرکت می‌کنند و با ضرب آهنگ پر از رنگ می‌شوند (می‌شود واکنش به موزیک را خاموش کرد).
- **ونوم:** خود جزیره به لجن سیاه زنده تبدیل می‌شود.
- **نوتیفیکیشن در یک خط:** با کلیک همان چت باز می‌شود. وقتی مشغول کار با جزیره‌ای، کنار آن منتظر می‌ماند.
- **کپی هوشمند:** لینکِ کپی‌شده باز می‌شود، حساب جواب می‌گیرد، تاریخ میلادی و شمسی به هم تبدیل می‌شوند.
- **نگه‌داشتن فایل:** فایل را روی جزیره رها کن؛ کنار هم می‌مانند تا دوباره بیرونشان بکشی.
- **یادداشت سریع:** `Ctrl+Alt+N` از هر جا. اگر در متن زمان باشد («۱۰ دقیقه دیگه چای») یادآور می‌شود.
- **رمزها:** رمز می‌سازد، سایت و ایمیل را می‌پرسد و ذخیره می‌کند (رمزنگاری‌شده با حساب ویندوز).
- **خواندن متن از صفحه:** `Ctrl+Alt+T`، دور متن کادر بکش؛ انگلیسی و فارسی. همه‌چیز روی سیستم خودت انجام می‌شود.
- **تایمر، تاریخچهٔ کپی با عکس، نشانگر میکروفون و دوربین، وضعیت اینترنت و VPN.**
- **راهنمای داخل برنامه:** بار اول خودش فهرست قابلیت‌ها را نشان می‌دهد؛ بعداً از تنظیمات، «What Wink can do».
- **آپدیت خودکار:** نسخهٔ جدید دانلود، با کلید پروژه بررسی و با یک کلیک نصب می‌شود.

### وینک‌فون (اپ اندروید)
اپ `Wink-Phone.apk` (از آخرین ریلیز) مثل یک پیام‌رسان با پنل 📱 وینک گفت‌وگو می‌کند: متن، عکس، ویدیو و فایل در دو جهت.
روی یک وای‌فای مستقیم و بدون محدودیت حجم؛ جای دیگر از راه ربات بله‌ی خودت، رمزنگاری‌شده (AES-256-GCM) و تکه‌تکه.
برای جفت‌کردن، کد QR پنل 📱 را با اپ اسکن کن.

### نصب

فایل **[Wink-Setup.exe](https://github.com/sahandmarami/wink/releases/latest/download/Wink-Setup.exe)** را دانلود و اجرا کن.
فقط برای کاربر فعلی نصب می‌شود و دسترسی ادمین نمی‌خواهد.

### حریم خصوصی

Wink هیچ درخواست اینترنتی‌ای نمی‌فرستد، به‌جز بررسی همین مخزن برای نسخهٔ جدید (که می‌شود خاموشش کرد).
نوتیفیکیشن‌ها، کلیپ‌بورد، یادداشت‌ها و رمزها روی سیستم خودت می‌مانند.

</div>
