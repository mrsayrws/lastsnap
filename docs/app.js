/* LastSnap website — theme, bilingual EN/AR switching, screenshot viewer. */
(function () {
  "use strict";

  var root = document.documentElement;
  var ASSETS = "assets/screens/";

  /* ------------------------------------------------------------------ i18n */
  var STR = {
    en: {
      "skip": "Skip to content",
      "meta.title": "LastSnap — The last screenshot app you'll ever need",
      "meta.desc": "LastSnap is a native Rust screenshot, annotation and OCR tool for Windows. Press Ctrl+Shift+S, mark it up in Arabic or English, and copy text out of any image — offline and in milliseconds.",
      "nav.film": "Film",
      "nav.features": "Features",
      "nav.tour": "Screenshots",
      "nav.shortcuts": "Shortcuts",
      "nav.installer": "Installer",
      "nav.faq": "FAQ",
      "nav.download": "Download",
      "nav.github": "LastSnap on GitHub",
      "theme.toggle": "Switch between dark and light",

      "hero.badge": "v0.1.0 · Windows 10 & 11 · Free & open source",
      "hero.t1": "The last screenshot app",
      "hero.t2": "you'll ever need.",
      "hero.sub": "LastSnap is a native Rust screenshot, annotation and OCR tool for Windows. Press Ctrl+Shift+S, drag a region, mark it up in Arabic or English, and copy the text straight out of any image — in milliseconds, completely offline.",
      "hero.download": "Download for Windows",
      "hero.portable": "Portable .exe",
      "hero.source": "View source",
      "hero.m1": "14.5 MB installer",
      "hero.m2": "Lives in Windows",
      "hero.m3": "No account, no cloud",
      "hero.m4": "Dark & light themes",
      "hero.chip.capture": "Capture region",
      "hero.chip.ocr": "Offline OCR · Arabic (Saudi Arabia)",
      "hero.chip.ocr2": "17 lines ready to copy",
      "hero.alt": "LastSnap editor showing an annotated quarterly report with an open OCR text panel",
      "hero.palette.alt": "LastSnap clipboard palette with recent text and image clips",

      "stats.1l": "One-click installer into Program Files, with Settings in the Start menu and Windows Settings.",
      "stats.2l": "Arabic OCR on a full report page, measured on a real capture.",
      "stats.3l": "Offline. Windows OCR runs on your PC — nothing is uploaded.",
      "stats.4l": "Electron, browsers or runtimes to download. Just native Rust and Win32.",

      "film.kicker": "Launch film",
      "film.title": "Thirty seconds. The whole app.",
      "film.meta": "0:30 · 1080p30 · Every frame rendered from the real v0.1.0 app",
      "film.download": "Download the MP4 (5 MB)",

      "features.kicker": "Everything in one shortcut",
      "features.title": "Small app. Serious tool.",
      "features.sub": "Built from scratch to feel instant, look like it belongs on Windows, and stay out of your way.",
      "f.cap.tag": "01 · Capture",
      "f.cap.title": "Capture a region in one shortcut",
      "f.cap.text": "Ctrl+Shift+S dims the screen, shows pixel dimensions as you drag, and opens the editor the moment you release. Multi-monitor and high-DPI aware.",
      "f.cap.alt": "LastSnap region capture overlay with a selected report window and pixel dimensions",
      "f.pal.tag": "02 · Clipboard",
      "f.pal.title": "A clipboard you'll actually use",
      "f.pal.text": "Every text and image clip lands in a searchable history. Press Ctrl+Shift+V anywhere for a fast Rust palette — or let LastSnap take over Ctrl+V.",
      "f.pal.alt": "LastSnap clipboard palette overlaying the desktop with a list of recent text and image clips",
      "f.annotate.t": "Annotation that keeps up",
      "f.annotate.d": "Pen, arrow, rectangle, ellipse, highlight, pixel blur, numbered step badges, crop and text — with colour swatches, live stroke controls and full undo.",
      "f.ocr.t": "Text right out of the picture",
      "f.ocr.d": "The OCR engine built into Windows reads every language pack installed on your PC, picks the best match automatically, and hands you clean text or copyable OCR boxes.",
      "f.arabic.t": "Arabic & English, shaped properly",
      "f.arabic.d": "Cosmic Text shaping means right-to-left Arabic, mixed-script lines and emoji render the way they should — in annotations, inputs and OCR results alike.",
      "f.design.t": "Monochrome, made with care",
      "f.design.d": "Hand-painted icons, a custom title bar, crisp dark and light themes and zero clutter. The interface stays black, white and grey so your screenshot is the star.",
      "f.native.t": "Native Rust. No heavyweight runtime.",
      "f.native.d": "No Electron, no bundled browser, no background telemetry. Capture talks to Win32 GDI directly and the whole app fits in an 8.9 MB executable.",
      "f.setup.t": "An installer that becomes part of Windows",
      "f.setup.d": "Installs for every account into Program Files, adds LastSnap Settings to the Start menu and Windows Settings → Apps → LastSnap → Modify, keeps running quietly in the background, and uninstalls cleanly.",

      "tour.kicker": "Take a look",
      "tour.title": "Made to feel at home on Windows.",
      "tour.sub": "Real screenshots of LastSnap v0.1.0 in dark and light themes. Switch the site theme to see both.",
      "tour.tab.app": "The app",
      "tour.tab.setup": "Installer",
      "tour.hint": "Click any image to open it full size",
      "tour.prev": "Previous screenshot",
      "tour.next": "Next screenshot",

      "shot.editor": "Editor — arrow, highlight, pixel blur and a shaped Arabic + English note, with OCR already finished (Arabic · 367 ms).",
      "shot.home": "Home — shortcuts, recent captures and a live view of what's running in the background.",
      "shot.clipboard": "Clipboard — searchable text and image history, pinned items and one-keystroke paste.",
      "shot.settings": "Settings — theme, startup, tray, Print Screen, saving, history and OCR language.",
      "shot.overlay": "Capture overlay — pixel dimensions while you drag, Enter to confirm, Esc to cancel.",
      "shot.palette": "Clipboard palette — Ctrl+Shift+V over any app, with search, paste and image previews.",
      "shot.installer": "Setup — install for all users or just you, choose the install location and review shortcuts and startup.",
      "shot.installerTools": "Optional extras — Print Screen, Ctrl+V palette, Use LastSnap for images and removing old Windows tools.",
      "shot.installerDone": "Ready — choose Open LastSnap now or Open Default apps settings to pick LastSnap for images, then Finish.",
      "shot.uninstall": "Uninstall — clearly lists everything that will be removed, with an option to keep your settings.",
      "shot.uninstallDone": "Done — program files, shortcuts, startup entry and registry keys cleaned up; your screenshots stay in Pictures.",

      "shortcuts.kicker": "Muscle memory",
      "shortcuts.title": "Learn it in ten seconds.",
      "shortcuts.sub": "Two global shortcuts run the whole app. Inside the editor, every tool is a single key away.",
      "sc.hk1.t": "Capture region",
      "sc.hk1.d": "Dim the screen, drag a region, then annotate, OCR, copy or save it in the editor.",
      "sc.hk2.t": "Clipboard palette",
      "sc.hk2.d": "Search, preview and paste any recent text or image clip — in any app, any time.",
      "sc.hk3.t": "Capture with Print Screen",
      "sc.optional": "Optional",
      "sc.hk3.d": "Off by default. A switch in Setup hands Print Screen to LastSnap and turns Windows' own snip off.",
      "sc.tools.title": "Editor tools",
      "sc.tool.select": "Select",
      "sc.tool.pen": "Pen",
      "sc.tool.arrow": "Arrow",
      "sc.tool.rect": "Rectangle",
      "sc.tool.ellipse": "Ellipse",
      "sc.tool.highlight": "Highlight",
      "sc.tool.blur": "Blur",
      "sc.tool.text": "Text",
      "sc.tool.step": "Step badge",
      "sc.tool.crop": "Crop",
      "sc.cmd.title": "Commands",
      "sc.cmd.copy": "Copy marked-up image to clipboard",
      "sc.cmd.save": "Save PNG to your save folder",
      "sc.cmd.saveas": "Save as… to a file you choose (PNG)",
      "sc.cmd.undo": "Undo",
      "sc.cmd.redo": "Redo",
      "sc.cmd.delete": "Remove the selected annotation",
      "sc.cmd.enter": "Confirm text or crop",
      "sc.cmd.esc": "Cancel a drawing, deselect, or close the editor",
      "sc.cmd.zoom": "Zoom the canvas · pan with the middle mouse button",
      "sc.cmd.search": "Search your clipboard (in the app)",

      "installer.kicker": "Installer",
      "installer.title": "Set up once. Forget it's there.",
      "installer.sub": "A single 14.5 MB executable built with the same care as the app. By default it installs for every account into %ProgramFiles%\\LastSnap, adds LastSnap Settings to the Start menu and Windows Settings, and starts quietly in the background the moment setup finishes.",
      "inst.o0.t": "All users or just me",
      "inst.o0.d": "All users installs into Program Files with one admin prompt; Just me installs into AppData with no prompt at all.",
      "inst.o1.t": "Launch at startup",
      "inst.o1.d": "Starts quietly in the background when you sign in, so Ctrl+Shift+S is ready instantly.",
      "inst.o2.t": "Keep running in the background",
      "inst.o2.d": "Closing the window keeps LastSnap alive in the tray, like a built-in Windows feature.",
      "inst.o3.t": "Desktop shortcut",
      "inst.o3.d": "Puts a LastSnap icon on your desktop.",
      "inst.o4.t": "Print Screen key",
      "inst.o4.d": "Lets Print Screen start a LastSnap capture and switches Windows' own snip hotkey off.",
      "inst.o5.t": "Ctrl+V clipboard palette",
      "inst.o5.d": "Swaps plain paste for LastSnap's fast palette in every app. Ctrl+Shift+V always works either way.",
      "inst.o6.t": "Use LastSnap for images",
      "inst.o6.d": "Adds LastSnap to “Open with” and registers it for PNG, JPG, BMP, WebP and GIF, then offers to open Default apps so you can confirm the choice.",
      "inst.o7.t": "Remove Windows Snipping Tool or Photos",
      "inst.o7.d": "Shown only when those Store apps are actually installed, and never ticked by default.",
      "inst.tag.recommended": "Recommended",
      "inst.tag.optional": "Optional",
      "inst.tag.system": "System",
      "inst.cli1": "Unattended install: Program Files when run as administrator, otherwise your account.",
      "inst.cli2": "Install into a folder of your choice.",
      "inst.cli3": "Remove LastSnap, or run Uninstall.exe from the Start menu folder.",
      "inst.cli4": "Keep your theme, OCR languages and save folder while uninstalling.",
      "inst.cli5": "Install for all users (Program Files, admin) or only your account.",
      "inst.cli6": "Fine-tune silent installs: skip background start, startup, desktop shortcut, Print Screen or viewer registration, or enable the Ctrl+V palette.",
      "inst.cap1": "Setup — one page, every option in plain words.",
      "inst.cap2": "Optional extras — including replacing Snipping Tool and Photos when they're installed.",
      "inst.cap3": "Ready — LastSnap is already running in the background, with Settings in the Start menu and Windows Settings.",

      "download.kicker": "Download",
      "download.title": "Try LastSnap v0.1.0",
      "download.sub": "Free and open source under the MIT licence. For 64-bit Windows 10 and Windows 11.",
      "download.appmeta": "Version 0.1.0 · x64 · English & Arabic",
      "download.card1.t": "Installer — recommended",
      "download.card1.d": "installs into Program Files with Settings in Windows, runs in the background, includes an uninstaller",
      "download.card2.t": "Portable app",
      "download.card2.d": "just the executable, run it from any folder",
      "download.sums": "SHA-256 checksums",
      "download.release": "All releases & notes",
      "download.note": "LastSnap isn't code-signed yet, so Windows SmartScreen may warn on first launch — choose “More info” → “Run anyway”. Every release includes SHA-256 checksums and the full source.",

      "faq.kicker": "Questions",
      "faq.title": "Good to know.",
      "faq.q1": "Is LastSnap really native?",
      "faq.a1": "Yes. It's written in Rust, with eframe/egui for the interface, Win32 GDI for screen capture and Windows.Media.Ocr for text recognition. There is no Electron, Chromium, WebView2 or Python runtime — the app is one 8.9 MB executable.",
      "faq.q2": "Does it work in Arabic?",
      "faq.a2": "Yes. Text annotations and inputs are shaped with Cosmic Text, so Arabic letters join correctly and mixed Arabic/English lines read right-to-left as expected. OCR automatically picks an installed Arabic language pack (ar-SA on our test machine) and returns the extracted lines ready to copy.",
      "faq.q3": "Does OCR need an internet connection?",
      "faq.a3": "No. LastSnap uses the OCR engine that ships with Windows, so recognition runs entirely on your PC and supports every OCR language installed there. Add more under Windows Settings → Time & language → Language & region.",
      "faq.q4": "Where are my screenshots saved?",
      "faq.a4": "Only where you tell it to. Images are saved when you press Save, Save as…, or turn on auto-save. The default folder is Pictures\\LastSnap and you can change it in Settings. Clipboard history and editor undo live in memory only.",
      "faq.q5": "Will uninstalling leave junk behind?",
      "faq.a5": "No. The uninstaller removes the program files, the LastSnap Start menu folder, the desktop shortcut, the Windows Settings entry, the startup entry, image-viewer registration and the Print Screen takeover (restoring Windows' own snip shortcut), then deletes itself. Your settings in %APPDATA%\\LastSnap are removed too unless you tick “Keep my LastSnap settings”.",
      "faq.q6": "What happens if I let it replace Ctrl+V?",
      "faq.a6": "LastSnap installs a low-level keyboard hook that opens its clipboard palette on Ctrl+V, while Ctrl+Shift+V always opens it anyway. You can switch the takeover off at any time in Settings, or leave it unchecked during setup.",
      "faq.q7": "Can Setup remove Snipping Tool or Photos?",
      "faq.a7": "Only if you ask it to. Those checkboxes exist for people who want LastSnap to be their one screenshot or image tool, they're off by default, and they only appear when the matching Microsoft Store app is installed. LastSnap never removes them silently.",
      "faq.q8": "Does LastSnap send anything to the internet?",
      "faq.a8": "No. There is no telemetry, no analytics and no auto-updater phoning home. The only network activity is when you click a link such as GitHub or this website.",
      "faq.q9": "Does LastSnap keep running after I close the window?",
      "faq.a9": "Yes. By default, closing the window hides it to the tray so Ctrl+Shift+S keeps working like a built-in Windows feature. Turn off “Keep running in the background” in LastSnap Settings if you'd rather closing the window quit the app.",

      "footer.tagline": "The last screenshot app you'll ever need. Native Rust, offline OCR, monochrome by design.",
      "footer.col.product": "Product",
      "footer.col.resources": "Resources",
      "footer.link.github": "Source code",
      "footer.link.releases": "Releases",
      "footer.link.issues": "Report an issue",
      "footer.link.license": "MIT License",
      "footer.rights": "© 2026 LastSnap contributors · Released under the MIT License.",
      "footer.built": "Built with Rust on Windows. Everything stays on your PC.",

      "lightbox.close": "Close preview",
      "lightbox.label": "Screenshot preview",
      "tabs.label": "Screenshot gallery"
    },
    ar: {
      "skip": "تخطَّ إلى المحتوى",
      "meta.title": "LastSnap — آخر تطبيق لقطات شاشة ستحتاج إليه",
      "meta.desc": "LastSnap أداة أصلية مكتوبة بلغة Rust للقطات الشاشة والتعليق عليها واستخراج النصوص في ويندوز. اضغط Ctrl+Shift+S، وعلّم على الصورة بالعربية أو الإنجليزية، وانسخ النص من أي صورة — دون اتصال وخلال أجزاء من الثانية.",
      "nav.film": "الفيديو",
      "nav.features": "المزايا",
      "nav.tour": "اللقطات",
      "nav.shortcuts": "الاختصارات",
      "nav.installer": "المثبّت",
      "nav.faq": "الأسئلة",
      "nav.download": "تحميل",
      "nav.github": "LastSnap على GitHub",
      "theme.toggle": "التبديل بين السمة الداكنة والفاتحة",

      "hero.badge": "الإصدار 0.1.0 · ويندوز 10 و11 · مجاني ومفتوح المصدر",
      "hero.t1": "آخر تطبيق لقطات شاشة",
      "hero.t2": "ستحتاج إليه.",
      "hero.sub": "LastSnap أداة أصلية مكتوبة بلغة Rust للقطات الشاشة والتعليق عليها واستخراج النصوص في ويندوز. اضغط Ctrl+Shift+S، واسحب منطقة، وعلّم عليها بالعربية أو الإنجليزية، وانسخ النص مباشرة من أي صورة — خلال أجزاء من الثانية ودون اتصال بالإنترنت.",
      "hero.download": "حمّل لويندوز",
      "hero.portable": "نسخة محمولة .exe",
      "hero.source": "عرض المصدر",
      "hero.m1": "مثبّت بحجم 14.5 ميغابايت",
      "hero.m2": "مثبّت داخل ويندوز",
      "hero.m3": "بلا حساب ولا سحابة",
      "hero.m4": "سمتان داكنة وفاتحة",
      "hero.chip.capture": "التقاط منطقة",
      "hero.chip.ocr": "استخراج النص دون اتصال · العربية (السعودية)",
      "hero.chip.ocr2": "17 سطرًا جاهزًا للنسخ",
      "hero.alt": "محرر LastSnap يعرض تقريرًا ربع سنويًا عليه تعليقات ولوحة نص OCR مفتوحة",
      "hero.palette.alt": "لوحة الحافظة في LastSnap تعرض أحدث النصوص والصور المنسوخة",

      "stats.1l": "مثبّت بنقرة واحدة في Program Files، مع الإعدادات في قائمة ابدأ وإعدادات ويندوز.",
      "stats.2l": "استخراج النص العربي من صفحة تقرير كاملة، بقياس فعلي على التقاط حقيقي.",
      "stats.3l": "دون اتصال. محرّك OCR من ويندوز يعمل على جهازك — لا يُرفع أي شيء.",
      "stats.4l": "من Electron أو متصفحات أو بيئات تشغيل تُنزَّل. Rust وWin32 فقط.",

      "film.kicker": "الفيديو التعريفي",
      "film.title": "ثلاثون ثانية. التطبيق كله.",
      "film.meta": "0:30 · دقة 1080p بمعدل 30 إطارًا · كل إطار مُشتق من تطبيق v0.1.0 الحقيقي",
      "film.download": "تنزيل ملف MP4 (5 ميغابايت)",

      "features.kicker": "كل شيء باختصار واحد",
      "features.title": "تطبيق صغير. أداة جادّة.",
      "features.sub": "بُني من الصفر ليكون فوريًا، وأنيقًا بما يليق بويندوز، وبعيدًا عن طريقك.",
      "f.cap.tag": "01 · الالتقاط",
      "f.cap.title": "التقط أي منطقة باختصار واحد",
      "f.cap.text": "يُعتّم Ctrl+Shift+S الشاشة، ويعرض أبعاد البكسل أثناء السحب، ويفتح المحرر فور إفلات الزر. يدعم الشاشات المتعددة ودقّة العرض العالية.",
      "f.cap.alt": "طبقة التقاط المنطقة في LastSnap مع تحديد نافذة تقرير وعرض الأبعاد بالبكسل",
      "f.pal.tag": "02 · الحافظة",
      "f.pal.title": "حافظة ستستخدمها فعلًا",
      "f.pal.text": "كل نص أو صورة تنسخها تصل إلى سجل قابل للبحث. اضغط Ctrl+Shift+V في أي مكان لتفتح لوحة سريعة مكتوبة بـ Rust — أو دع LastSnap يستبدل Ctrl+V.",
      "f.pal.alt": "لوحة الحافظة في LastSnap فوق سطح المكتب مع قائمة بأحدث النصوص والصور المنسوخة",
      "f.annotate.t": "تعليقات تواكب سرعتك",
      "f.annotate.d": "قلم وسهم ومستطيل وبيضاوي وتظليل وتمويه بكسلي وأرقام خطوات واقتصاص ونص — مع ألوان وأدوات تحكّم فورية وتراجع كامل.",
      "f.ocr.t": "النص من داخل الصورة",
      "f.ocr.d": "يقرأ محرّك OCR المدمج في ويندوز كل حزمة لغات مثبتة على جهازك، ويختار الأنسب تلقائيًا، ويعطيك نصًا نظيفًا أو مربّعات OCR قابلة للنسخ.",
      "f.arabic.t": "عربية وإنجليزية بأحرف متّصلة",
      "f.arabic.d": "تشكيل الحروف عبر Cosmic Text يعني أن العربية من اليمين إلى اليسار والأسطر المختلطة والإيموجي تُعرض كما ينبغي — في التعليقات والحقول ونتائج OCR.",
      "f.design.t": "أحادي اللون بعناية فائقة",
      "f.design.d": "أيقونات مرسومة يدويًا، وشريط عنوان مخصّص، وسمتان داكنة وفاتحة أنيقتان، وبلا فوضى. تبقى الواجهة بالأبيض والأسود والرمادي لتكون لقطتك هي البطلة.",
      "f.native.t": "Rust أصلي بلا بيئات ثقيلة",
      "f.native.d": "بلا Electron ولا متصفح مضمّن ولا تتبّع خفي. يخاطب الالتقاط Win32 GDI مباشرة، والتطبيق كله ملف تنفيذي بحجم 8.9 ميغابايت.",
      "f.setup.t": "مثبّت يصبح جزءًا من ويندوز",
      "f.setup.d": "يثبّت التطبيق لكل الحسابات في Program Files، ويضيف إعدادات LastSnap إلى قائمة ابدأ وإلى إعدادات ويندوز ← التطبيقات ← LastSnap ← تعديل، ويبقى يعمل بهدوء في الخلفية، ويُزال دون بقايا.",

      "tour.kicker": "ألقِ نظرة",
      "tour.title": "مصمّم ليكون جزءًا من ويندوز.",
      "tour.sub": "لقطات حقيقية من LastSnap 0.1.0 بالسمتين الداكنة والفاتحة. بدّل سمة الموقع لرؤية الاثنتين.",
      "tour.tab.app": "التطبيق",
      "tour.tab.setup": "المثبّت",
      "tour.hint": "اضغط على أي صورة لعرضها بالحجم الكامل",
      "tour.prev": "الصورة السابقة",
      "tour.next": "الصورة التالية",

      "shot.editor": "المحرر — سهم وتظليل وتمويه بكسلي وملاحظة عربية وإنجليزية متشكّلة، مع انتهاء استخراج النص تلقائيًا (العربية · 367 مللي ثانية).",
      "shot.home": "الرئيسية — الاختصارات وآخر اللقطات وحالة مباشرة لما يعمل في الخلفية.",
      "shot.clipboard": "الحافظة — سجل نصوص وصور قابل للبحث، وعناصر مثبّتة، ولصق بضغطة واحدة.",
      "shot.settings": "الإعدادات — السمة وبدء التشغيل وشريط النظام وPrint Screen والحفظ والسجل ولغة OCR.",
      "shot.overlay": "طبقة الالتقاط — الأبعاد بالبكسل أثناء السحب، وEnter للتأكيد وEsc للإلغاء.",
      "shot.palette": "لوحة الحافظة — Ctrl+Shift+V فوق أي تطبيق، مع البحث واللصق ومعاينة الصور.",
      "shot.installer": "المثبّت — التثبيت لكل المستخدمين أو لحسابك فقط، واختيار مكان التثبيت، ومراجعة الاختصارات والتشغيل.",
      "shot.installerTools": "إضافات اختيارية — Print Screen ولوحة Ctrl+V واستخدام LastSnap للصور وإزالة الأدوات القديمة.",
      "shot.installerDone": "جاهز — اختر فتح LastSnap الآن أو فتح إعدادات التطبيقات الافتراضية لاختيار LastSnap للصور، ثم اضغط إنهاء.",
      "shot.uninstall": "الإزالة — تعرض بوضوح كل ما سيُحذف، مع خيار الاحتفاظ بإعداداتك.",
      "shot.uninstallDone": "تم — حُذفت ملفات البرنامج والاختصارات ومدخل بدء التشغيل ومفاتيح التسجيل، وما زالت لقطاتك في مجلد الصور.",

      "shortcuts.kicker": "ذاكرة العضلات",
      "shortcuts.title": "تتعلّمه في عشر ثوانٍ.",
      "shortcuts.sub": "اختصاران عامّان يشغّلان التطبيق كله. وداخل المحرر، كل أداة على بُعد مفتاح واحد.",
      "sc.hk1.t": "التقاط منطقة",
      "sc.hk1.d": "عتّم الشاشة، واسحب منطقة، ثم علّق عليها أو استخرج نصها أو انسخها أو احفظها من المحرر.",
      "sc.hk2.t": "لوحة الحافظة",
      "sc.hk2.d": "ابحث وعاين والصق أي نص أو صورة نسختها مؤخرًا — في أي تطبيق وفي أي وقت.",
      "sc.hk3.t": "التقاط عبر Print Screen",
      "sc.optional": "اختياري",
      "sc.hk3.d": "معطّل افتراضيًا. مفتاح في المثبّت يسلّم Print Screen إلى LastSnap ويعطّل القص الخاص بويندوز.",
      "sc.tools.title": "أدوات المحرر",
      "sc.tool.select": "تحديد",
      "sc.tool.pen": "قلم",
      "sc.tool.arrow": "سهم",
      "sc.tool.rect": "مستطيل",
      "sc.tool.ellipse": "بيضاوي",
      "sc.tool.highlight": "تظليل",
      "sc.tool.blur": "تمويه",
      "sc.tool.text": "نص",
      "sc.tool.step": "رقم خطوة",
      "sc.tool.crop": "اقتصاص",
      "sc.cmd.title": "الأوامر",
      "sc.cmd.copy": "نسخ الصورة المعلَّق عليها إلى الحافظة",
      "sc.cmd.save": "حفظ PNG في مجلد الحفظ",
      "sc.cmd.saveas": "حفظ باسم… إلى ملف تختاره (PNG)",
      "sc.cmd.undo": "تراجع",
      "sc.cmd.redo": "إعادة",
      "sc.cmd.delete": "حذف التعليق المحدّد",
      "sc.cmd.enter": "تأكيد النص أو الاقتصاص",
      "sc.cmd.esc": "إلغاء الرسم أو إلغاء التحديد أو إغلاق المحرر",
      "sc.cmd.zoom": "تكبير اللوحة · التحريك بالزر الأوسط للفأرة",
      "sc.cmd.search": "البحث في الحافظة (داخل التطبيق)",

      "installer.kicker": "المثبّت",
      "installer.title": "ثبّته مرة، وانسَ أنه موجود.",
      "installer.sub": "ملف تنفيذي واحد بحجم 14.5 ميغابايت بُني بالعناية نفسها التي بُني بها التطبيق. افتراضيًا يثبّت التطبيق لكل الحسابات في %ProgramFiles%\\LastSnap، ويضيف إعدادات LastSnap إلى قائمة ابدأ وإعدادات ويندوز، ويبدأ العمل بهدوء في الخلفية فور انتهاء التثبيت.",
      "inst.o0.t": "كل المستخدمين أو أنا فقط",
      "inst.o0.d": "خيار «كل المستخدمين» يثبّت في Program Files بمطالبة صلاحيات واحدة، و«أنا فقط» يثبّت في AppData دون أي مطالبة.",
      "inst.o1.t": "التشغيل مع بدء التشغيل",
      "inst.o1.d": "يبدأ بهدوء في الخلفية عند تسجيل الدخول، ليكون Ctrl+Shift+S جاهزًا فورًا.",
      "inst.o2.t": "البقاء في الخلفية",
      "inst.o2.d": "إغلاق النافذة يُبقي LastSnap يعمل في شريط النظام، وكأنه ميزة أصلية في ويندوز.",
      "inst.o3.t": "اختصار على سطح المكتب",
      "inst.o3.d": "يضع أيقونة LastSnap على سطح مكتبك.",
      "inst.o4.t": "مفتاح Print Screen",
      "inst.o4.d": "يجعل Print Screen يبدأ التقاطًا في LastSnap ويعطّل اختصار القص الخاص بويندوز.",
      "inst.o5.t": "لوحة الحافظة عبر Ctrl+V",
      "inst.o5.d": "يستبدل اللصق العادي بلوحة LastSnap السريعة في كل التطبيقات. ويظل Ctrl+Shift+V يعمل دائمًا في كل الأحوال.",
      "inst.o6.t": "استخدام LastSnap للصور",
      "inst.o6.d": "يضيف LastSnap إلى «فتح باستخدام» ويسجّله لصيغ PNG وJPG وBMP وWebP وGIF، ثم يعرض فتح «التطبيقات الافتراضية» لتأكيد الاختيار.",
      "inst.o7.t": "إزالة Snipping Tool أو Photos من ويندوز",
      "inst.o7.d": "يظهر فقط عندما تكون تلك التطبيقات من المتجر مثبّتة فعلًا، ولا يُحدَّد افتراضيًا أبدًا.",
      "inst.tag.recommended": "مُستحسن",
      "inst.tag.optional": "اختياري",
      "inst.tag.system": "نظامي",
      "inst.cli1": "تثبيت صامت: في Program Files عند التشغيل كمسؤول، وإلا لحسابك أنت.",
      "inst.cli2": "التثبيت في مجلد تختاره.",
      "inst.cli3": "إزالة LastSnap، أو شغّل Uninstall.exe من مجلد LastSnap في قائمة ابدأ.",
      "inst.cli4": "الاحتفاظ بالسمة ولغات OCR ومجلد الحفظ عند الإزالة.",
      "inst.cli5": "التثبيت لكل المستخدمين (Program Files، صلاحيات مدير) أو لحسابك فقط.",
      "inst.cli6": "ضبط التثبيت الصامت: تخطّي التشغيل في الخلفية أو بدء التشغيل أو اختصار سطح المكتب أو Print Screen أو تسجيل عارض الصور، أو تفعيل لوحة Ctrl+V.",
      "inst.cap1": "المثبّت — صفحة واحدة وكل خيار موضّح بعبارات بسيطة.",
      "inst.cap2": "إضافات اختيارية — بينها استبدال Snipping Tool وPhotos عند تثبيتهما.",
      "inst.cap3": "جاهز — LastSnap يعمل بالفعل في الخلفية، والإعدادات في قائمة ابدأ وإعدادات ويندوز.",

      "download.kicker": "تحميل",
      "download.title": "جرّب LastSnap 0.1.0",
      "download.sub": "مجاني ومفتوح المصدر برخصة MIT. لإصدارات 64 بت من ويندوز 10 وويندوز 11.",
      "download.appmeta": "الإصدار 0.1.0 · x64 · الإنجليزية والعربية",
      "download.card1.t": "المثبّت — مُستحسن",
      "download.card1.d": "يثبّت في Program Files مع الإعدادات داخل ويندوز، ويعمل في الخلفية، ويتضمّن أداة إزالة",
      "download.card2.t": "التطبيق المحمول",
      "download.card2.d": "الملف التنفيذي فقط، شغّله من أي مجلد",
      "download.sums": "بصمات SHA-256",
      "download.release": "كل الإصدارات وملاحظاتها",
      "download.note": "LastSnap غير موقّع رقميًا بعد، لذا قد يعرض SmartScreen في ويندوز تحذيرًا عند أول تشغيل — اختر «مزيد من المعلومات» ثم «التشغيل على أي حال». كل إصدار يتضمّن بصمات SHA-256 والمصدر الكامل.",

      "faq.kicker": "أسئلة",
      "faq.title": "من المفيد أن تعرف.",
      "faq.q1": "هل LastSnap أصلي فعلًا؟",
      "faq.a1": "نعم. مكتوب بلغة Rust، مع eframe/egui للواجهة، وWin32 GDI لالتقاط الشاشة، وWindows.Media.Ocr للتعرّف على النصوص. لا يوجد Electron ولا Chromium ولا WebView2 ولا Python — التطبيق ملف تنفيذي واحد بحجم 8.9 ميغابايت.",
      "faq.q2": "هل يعمل بالعربية؟",
      "faq.a2": "نعم. تُشكَّل التعليقات النصية والحقول عبر Cosmic Text، فتتّصل الحروف العربية بشكل صحيح وتُقرأ الأسطر المختلطة عربيًا وإنجليزيًا من اليمين إلى اليسار كما هو متوقّع. ويختار OCR تلقائيًا حزمة اللغة العربية المثبتة (ar-SA في جهاز اختبارنا) ويعيد الأسطر المستخرجة جاهزة للنسخ.",
      "faq.q3": "هل يحتاج استخراج النص إلى اتصال بالإنترنت؟",
      "faq.a3": "لا. يستخدم LastSnap محرّك OCR المرفق مع ويندوز، لذا يتم التعرّف بالكامل على جهازك ويدعم كل لغات OCR المثبتة هناك. أضف المزيد من إعدادات ويندوز ← الوقت واللغة ← اللغة والمنطقة.",
      "faq.q4": "أين تُحفظ لقطاتي؟",
      "faq.a4": "لا تُحفظ إلا حيث تختار. تُحفظ الصور عند الضغط على «حفظ» أو «حفظ باسم…» أو عند تفعيل الحفظ التلقائي. المجلد الافتراضي هو Pictures\\LastSnap ويمكن تغييره من الإعدادات. سجل الحافظة وتراجع المحرر في الذاكرة فقط.",
      "faq.q5": "هل تترك إزالة التطبيق ملفات خلفها؟",
      "faq.a5": "لا. تزيل أداة الإزالة ملفات البرنامج ومجلد LastSnap في قائمة ابدأ واختصار سطح المكتب ومدخل إعدادات ويندوز ومدخل بدء التشغيل وتسجيل عارض الصور واستبدال Print Screen (وتعيد اختصار القص الخاص بويندوز)، ثم تحذف نفسها. وتُحذف إعداداتك في %APPDATA%\\LastSnap أيضًا ما لم تحدّد «الاحتفاظ بإعدادات LastSnap».",
      "faq.q6": "ماذا يحدث إذا سمحت له باستبدال Ctrl+V؟",
      "faq.a6": "يثبّت LastSnap خطّاف لوحة مفاتيح منخفض المستوى يفتح لوحة الحافظة عند الضغط على Ctrl+V، بينما يفتحها Ctrl+Shift+V دائمًا في كل الأحوال. يمكنك إيقاف الاستبدال في أي وقت من الإعدادات، أو تركه غير محدّد أثناء التثبيت.",
      "faq.q7": "هل يستطيع المثبّت إزالة Snipping Tool أو Photos؟",
      "faq.a7": "فقط إذا طلبت ذلك. خيارات الإزالة موجودة لمن يريد LastSnap أداةً وحيدة للقطات الشاشة والصور، وهي معطّلة افتراضيًا، ولا تظهر إلا عند تثبيت تطبيق المتجر المعني. لا يزيلها LastSnap بصمت أبدًا.",
      "faq.q8": "هل يرسل LastSnap أي شيء إلى الإنترنت؟",
      "faq.a8": "لا. لا يوجد تتبّع ولا تحليلات ولا محدّث تلقائي يتصل بالخادم. النشاط الشبكي الوحيد هو عند ضغطك على رابط مثل GitHub أو هذا الموقع.",
      "faq.q9": "هل يبقى LastSnap يعمل بعد إغلاق النافذة؟",
      "faq.a9": "نعم. افتراضيًا يُخفي إغلاق النافذة التطبيق في شريط النظام ليبقى Ctrl+Shift+S يعمل كميزة أصلية في ويندوز. أوقف خيار «البقاء في الخلفية» من إعدادات LastSnap إذا أردت أن يؤدي إغلاق النافذة إلى إنهاء التطبيق.",

      "footer.tagline": "آخر تطبيق لقطات شاشة ستحتاج إليه. Rust أصلي، واستخراج نصوص دون اتصال، وتصميم أحادي اللون.",
      "footer.col.product": "المنتج",
      "footer.col.resources": "مصادر",
      "footer.link.github": "الشيفرة المصدرية",
      "footer.link.releases": "الإصدارات",
      "footer.link.issues": "الإبلاغ عن مشكلة",
      "footer.link.license": "رخصة MIT",
      "footer.rights": "© 2026 مساهمو LastSnap · صدر برخصة MIT.",
      "footer.built": "مبني بلغة Rust على ويندوز. كل شيء يبقى على جهازك.",

      "lightbox.close": "إغلاق المعاينة",
      "lightbox.label": "معاينة اللقطة",
      "tabs.label": "معرض اللقطات"
    }
  };

  /* --------------------------------------------------------------- gallery */
  var SHOTS = {
    app: [
      { key: "editor", dark: "editor-dark.png", light: "editor-light.png", w: 1180, h: 780 },
      { key: "home", dark: "home-dark.png", light: "home-light.png", w: 1180, h: 780 },
      { key: "clipboard", dark: "clipboard-dark.png", light: "clipboard-light.png", w: 1180, h: 780 },
      { key: "settings", dark: "settings-dark.png", light: "settings-light.png", w: 1180, h: 780 },
      { key: "overlay", src: "capture-overlay.png", w: 1600, h: 1000 },
      { key: "palette", src: "clipboard-palette.png", w: 700, h: 548, cls: "small" }
    ],
    setup: [
      { key: "installer", src: "installer.png", w: 820, h: 720, cls: "portrait" },
      { key: "installerTools", src: "installer-tools.png", w: 820, h: 720, cls: "portrait" },
      { key: "installerDone", src: "installer-done.png", w: 820, h: 720, cls: "portrait" },
      { key: "uninstall", src: "uninstall.png", w: 820, h: 720, cls: "portrait" },
      { key: "uninstallDone", src: "uninstall-done.png", w: 820, h: 720, cls: "portrait" }
    ]
  };

  var state = {
    lang: root.lang === "ar" ? "ar" : "en",
    theme: root.getAttribute("data-theme") === "light" ? "light" : "dark",
    group: "app",
    index: 0
  };

  function t(key) {
    var dict = STR[state.lang] || STR.en;
    if (Object.prototype.hasOwnProperty.call(dict, key)) return dict[key];
    return STR.en[key] || key;
  }

  function $(sel, ctx) { return (ctx || document).querySelector(sel); }
  function $all(sel, ctx) { return Array.prototype.slice.call((ctx || document).querySelectorAll(sel)); }

  /* -------------------------------------------------------------- elements */
  var header = $("#siteHeader");
  var heroImg = $("#heroImg");
  var themeToggle = $("#themeToggle");
  var langEn = $("#langEn");
  var langAr = $("#langAr");
  var metaDesc = $("#metaDesc");
  var themeMeta = $('meta[name="theme-color"]');

  var stageImg = $("#stageImg");
  var stageCaption = $("#stageCaption");
  var stageCount = $("#stageCount");
  var stagePrev = $("#stagePrev");
  var stageNext = $("#stageNext");
  var thumbsWrap = $("#thumbs");
  var tabApp = $("#tabApp");
  var tabSetup = $("#tabSetup");
  var tourSection = $("#tour");

  var lightbox = $("#lightbox");
  var lightboxImg = $("#lightboxImg");
  var lightboxClose = $("#lightboxClose");
  var lastFocus = null;

  /* ---------------------------------------------------------------- viewer */
  function currentShots() { return SHOTS[state.group] || SHOTS.app; }

  function shotSrc(shot) {
    if (shot.dark) return ASSETS + (state.theme === "light" ? shot.light : shot.dark);
    return ASSETS + shot.src;
  }

  function renderViewer() {
    var shots = currentShots();
    if (state.index < 0) state.index = shots.length - 1;
    if (state.index >= shots.length) state.index = 0;
    var shot = shots[state.index];
    var alt = t("shot." + shot.key);

    stageImg.src = shotSrc(shot);
    stageImg.alt = alt;
    stageImg.width = shot.w;
    stageImg.height = shot.h;
    stageImg.className = "stage-img" + (shot.cls ? " " + shot.cls : "");
    stageCaption.textContent = alt;
    stageCount.textContent = (state.index + 1) + " / " + shots.length;

    var rtl = state.lang === "ar";
    tabApp.setAttribute("aria-selected", state.group === "app" ? "true" : "false");
    tabSetup.setAttribute("aria-selected", state.group === "setup" ? "true" : "false");

    thumbsWrap.innerHTML = "";
    shots.forEach(function (s, i) {
      var btn = document.createElement("button");
      btn.type = "button";
      btn.className = "thumb";
      btn.setAttribute("aria-current", i === state.index ? "true" : "false");
      btn.setAttribute("aria-label", t("shot." + s.key));
      btn.title = t("shot." + s.key);
      var img = document.createElement("img");
      img.src = shotSrc(s);
      img.alt = "";
      img.width = s.w;
      img.height = s.h;
      btn.appendChild(img);
      btn.addEventListener("click", function () {
        state.index = i;
        renderViewer();
      });
      thumbsWrap.appendChild(btn);
    });
  }

  function setGroup(group) {
    if (!SHOTS[group] || state.group === group) return;
    state.group = group;
    state.index = 0;
    renderViewer();
  }

  function step(delta) {
    var shots = currentShots();
    state.index = (state.index + delta + shots.length) % shots.length;
    renderViewer();
  }

  tabApp.addEventListener("click", function () { setGroup("app"); });
  tabSetup.addEventListener("click", function () { setGroup("setup"); });
  stagePrev.addEventListener("click", function () { step(-1); });
  stageNext.addEventListener("click", function () { step(1); });

  if (tourSection) {
    tourSection.addEventListener("keydown", function (e) {
      if (e.key !== "ArrowLeft" && e.key !== "ArrowRight") return;
      var rtl = state.lang === "ar";
      var forward = rtl ? e.key === "ArrowLeft" : e.key === "ArrowRight";
      e.preventDefault();
      step(forward ? 1 : -1);
    });
  }

  /* -------------------------------------------------------------- lightbox */
  function openLightbox() {
    lastFocus = document.activeElement;
    var shot = currentShots()[state.index];
    lightboxImg.src = shotSrc(shot);
    lightboxImg.alt = t("shot." + shot.key);
    lightbox.hidden = false;
    document.body.classList.add("no-scroll");
    lightboxClose.focus();
  }

  function closeLightbox() {
    if (lightbox.hidden) return;
    lightbox.hidden = true;
    document.body.classList.remove("no-scroll");
    if (lastFocus && lastFocus.focus) lastFocus.focus();
  }

  stageImg.addEventListener("click", openLightbox);
  lightboxClose.addEventListener("click", closeLightbox);
  lightbox.addEventListener("click", function (e) {
    if (e.target === lightbox) closeLightbox();
  });

  document.addEventListener("keydown", function (e) {
    if (e.key === "Escape") {
      if (!lightbox.hidden) closeLightbox();
    }
  });

  /* ----------------------------------------------------------------- theme */
  function applyTheme(theme) {
    state.theme = theme === "light" ? "light" : "dark";
    root.setAttribute("data-theme", state.theme);
    if (themeMeta) themeMeta.setAttribute("content", state.theme === "light" ? "#f4f4f6" : "#08080a");
    if (heroImg) {
      var next = heroImg.getAttribute("data-" + state.theme);
      if (next && heroImg.getAttribute("src") !== next) heroImg.setAttribute("src", next);
    }
    renderViewer();
    try { localStorage.setItem("lastsnap-theme", state.theme); } catch (err) {}
  }

  themeToggle.addEventListener("click", function () {
    applyTheme(state.theme === "dark" ? "light" : "dark");
  });

  /* -------------------------------------------------------------- language */
  function applyLang(lang) {
    state.lang = lang === "ar" ? "ar" : "en";
    var rtl = state.lang === "ar";
    root.lang = rtl ? "ar" : "en";
    root.dir = rtl ? "rtl" : "ltr";

    $all("[data-i18n]").forEach(function (el) {
      var key = el.getAttribute("data-i18n");
      el.textContent = t(key);
    });
    $all("[data-i18n-alt]").forEach(function (el) {
      el.alt = t(el.getAttribute("data-i18n-alt"));
    });
    $all("[data-i18n-aria]").forEach(function (el) {
      el.setAttribute("aria-label", t(el.getAttribute("data-i18n-aria")));
    });
    $all("[data-i18n-title]").forEach(function (el) {
      el.title = t(el.getAttribute("data-i18n-title"));
    });

    document.title = t("meta.title");
    if (metaDesc) metaDesc.setAttribute("content", t("meta.desc"));

    langEn.setAttribute("aria-pressed", rtl ? "false" : "true");
    langAr.setAttribute("aria-pressed", rtl ? "true" : "false");

    lightboxClose.setAttribute("aria-label", t("lightbox.close"));
    lightbox.setAttribute("aria-label", t("lightbox.label"));
    var tabs = $(".tabs");
    if (tabs) tabs.setAttribute("aria-label", t("tabs.label"));

    renderViewer();
    try { localStorage.setItem("lastsnap-lang", state.lang); } catch (err) {}
  }

  langEn.addEventListener("click", function () { if (state.lang !== "en") applyLang("en"); });
  langAr.addEventListener("click", function () { if (state.lang !== "ar") applyLang("ar"); });

  /* ---------------------------------------------------------------- header */
  function onScroll() {
    header.classList.toggle("scrolled", window.scrollY > 8);
  }
  window.addEventListener("scroll", onScroll, { passive: true });
  onScroll();

  /* --------------------------------------------------------- reveal on scroll */
  var revealEls = $all(".reveal");
  if ("IntersectionObserver" in window && !(window.matchMedia && window.matchMedia("(prefers-reduced-motion: reduce)").matches)) {
    var io = new IntersectionObserver(function (entries) {
      entries.forEach(function (entry) {
        if (entry.isIntersecting) {
          entry.target.classList.add("in");
          io.unobserve(entry.target);
        }
      });
    }, { threshold: 0.08, rootMargin: "0px 0px -36px 0px" });
    revealEls.forEach(function (el) { io.observe(el); });
  } else {
    revealEls.forEach(function (el) { el.classList.add("in"); });
  }

  /* ------------------------------------------------------------------- init */
  applyLang(state.lang);
  applyTheme(state.theme);
})();
