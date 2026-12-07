<div align="center">
  <img src="docs/assets/banner.png" alt="Starling Mods — Minecraft Java 26.3 on Android" width="100%">

  # ورشة مودات ستارلينغ · Starling Mods Workshop

  مودات **Starling Preview** (محرك Sunrise / ماين كرافت Java **26.3**) للهاتف — بواجهة عربية وإنجليزية، وأدوات جاهزة لبناء المودات القادمة.

  [![Mods CI](https://github.com/markosbin4u/Mod-starling-/actions/workflows/mods.yml/badge.svg)](https://github.com/markosbin4u/Mod-starling-/actions/workflows/mods.yml)
  [![Target: Starling Preview 8](https://img.shields.io/badge/Starling-Preview%208%20%C2%B7%2026.3-32dc73?style=flat-square&logo=data:image/svg+xml;base64,PHN2ZyB4bWxucz0iaHR0cDovL3d3dy53My5vcmcvMjAwMC9zdmciIHZpZXdCb3g9IjAgMCAxNiAxNiI+PHJlY3QgeD0iMiIgeT0iMiIgd2lkdGg9IjEyIiBoZWlnaHQ9IjEyIiByeD0iMyIgZmlsbD0iIzMyZGM3MyIvPjwvc3ZnPg==)](starling.json)
  [![Mods](https://img.shields.io/badge/Mods-1%20published-2ea043?style=flat-square)](MODS.md)
  [![Tooling: Python 3.11+ stdlib](https://img.shields.io/badge/Tooling-Python%203.11%2B%20stdlib-3776ab?style=flat-square)](tools/smod.py)
  [![License: MIT](https://img.shields.io/badge/License-MIT-f5cc60?style=flat-square)](LICENSE)

  **[📚 فهرس المودات](MODS.md)** · **[➕ إضافة مود جديد](docs/ADD_MOD.md)** · **[🔧 ملاحظات المحرك](docs/ENGINE_NOTES.md)** · **[💡 اقتراح مود](https://github.com/markosbin4u/Mod-starling-/issues/new?template=mod_idea.yml)** · **[English ↓](#english)**

</div>

---

## 📦 المودات المتاحة

كل مود له صفحة خاصة، ترجمة عربية وإنجليزية، وحزمة `.smod` جاهزة للتنزيل. يُولَّد هذا الجدول تلقائياً من ملفات المودات:

<!-- MODS:START -->
> آخر تحديث تلقائي بواسطة `python3 tools/smod.py catalog` · الهدف: **Starling Preview 8** (`26.3`) · العدد: **1**

| الأيقونة | المود | النوع | الإصدار | الحالة | تحميل `.smod` |
| :---: | --- | :---: | :---: | :---: | :---: |
| <img src="mods/infinite_trades/icon.png" width="40" height="40" alt="infinite_trades"> | **[Infinite Villager Trades](mods/infinite_trades/README.md)**<br><sub>`infinite_trades` · مقايضة لا نهائية مع القرويين والتاجر المتجول بدون نفاد الصفقات أو غلاء الطلب، مع فتح الصفقات المقفلة فور الضغط على القروي.</sub><br><sub>Unlimited villager and wandering trader trades: never out of stock, no demand price hikes (discounts kept), and locked offers restock on click.</sub> | `Native` ⚙️ | `0.1.0` | ✅ مُجرّب | [⬇️ `infinite_trades.smod`](https://raw.githubusercontent.com/markosbin4u/Mod-starling-/arena/7fbc5fa3-mod-starling/dist/infinite_trades.smod) |
<!-- MODS:END -->

> [!IMPORTANT]
> هذه المودات تستهدف **Starling Preview** المبني على محرك **Sunrise** (صيغة `.smod`)، وليست للنسخة المستقرة **Starling 0.9.0** المبنية على Horizon (`.hmod`). نسخة الهدف الحالية موثقة في [`starling.json`](starling.json).

---

## 📱 التثبيت السريع على الهاتف

1. حمّل ملف **`.smod`** للمود من الجدول بالأعلى على هاتفك.
2. افتح الملف من **التنزيلات** أو **مدير الملفات** واختر **Open with → Starling Preview**.
3. ادخل إلى **Options > Mods** وفعّل المود (وإن كان مود محتوى يضيف بلوكات/عناصر يمكنك اختياره أيضاً في **Create New World > More > Mods & Data Packs**).
4. حسب نوع المود:

| النوع | الخطوة الإضافية على الهاتف | المتطلبات |
| --- | --- | --- |
| **Content** 📦 | لا شيء — ادخل عالمك مباشرة | أي هاتف تدعمه Starling Preview |
| **Native** ⚙️ | اضغط **Compile** في أعلى صفحة المودات وانتظر، ثم **أعد تشغيل اللعبة** | أندرويد **ARM64 (64-bit)** + إنترنت؛ أعد الـ Compile بعد كل تحديث للتطبيق |

> إن كان خادم البناء مشغولاً أثناء **Compile**، جرّب بعد قليل أو استخدم **Use GitHub (slower)**. عند أي مشكلة، صدّر التشخيص من **Options > Diagnostics > Export** وافتح [بلاغ مشكلة](https://github.com/markosbin4u/Mod-starling-/issues/new?template=bug_report.yml).

---

## 🧰 مودك القادم يبدأ بأمر واحد

لا يحتاج الفحص والتعبئة وتوليد الأيقونات والفهرس سوى **Python 3.11+** بدون أي مكتبات خارجية:

```bash
# 1) أنشئ مود Native (سلوك/أوامر/إعدادات) أو Content (بلوكات/وصفات بدون Compile)
python3 tools/smod.py new my_mod --name "My Mod" --type native --theme emerald \
  --summary-ar "وصف عربي قصير للمود." --summary-en "Short English summary."

# 2) افحص كل المودات، وابنِ حزم dist/<id>.smod بشكل حتمي، وحدّث الفهرس تلقائياً
python3 tools/smod.py check --all
python3 tools/smod.py build --all
python3 tools/smod.py catalog

# 3) شغّل اختبارات الأدوات والقوالب (نفسها التي يشغّلها CI)
python3 tools/test_tooling.py
```

- **6 ألوان أيقونات جاهزة:** `emerald` · `ruby` · `sapphire` · `amethyst` · `gold` · `copper` (أو شبكة بكسل 16×16 مخصصة في `mod.json`).
- **فحص مدمج:** الـ manifest، تثبيت نسخة Starling، مراجع النماذج والوصفات والغنائم والتاغات داخل مساحة اسم المود، تطابق `en_us` مع `ar_sa`، حدود الأيقونة، وقواعد ZIP وCompile v2.
- **CI تلقائي:** يفحص كل Push وPR، ويتأكد أن الحزم والفهرس محدّثان، ويرفع ملفات `.smod` كـ Artifacts.

📖 الدليل الكامل خطوة بخطوة: **[docs/ADD_MOD.md](docs/ADD_MOD.md)** · خلاصة قواعد Starling/Sunrise: **[docs/ENGINE_NOTES.md](docs/ENGINE_NOTES.md)**.

---

## 🗂️ هيكل المستودع

```text
├── starling.json                 # نسخة Starling المستهدفة، الـ commit، الفرع، المؤلفون، الرخصة
├── mods/                         # كل مود في مجلد مستقل mods/<id>/
│   └── infinite_trades/
│       ├── sunrise-mod.toml      # هوية المود وإصداره وتثبيت البناء (لـ Native)
│       ├── mod.json              # وصف الفهرس AR/EN، الحالة، الاختبار، مواصفات الأيقونة (لا يدخل الحزمة)
│       ├── README.md             # صفحة المود (تُرفق داخل .smod أيضاً)
│       ├── Cargo.toml & src/     # كود Rust + اختبارات الوحدة (لـ Native)
│       ├── assets/ & data/       # الترجمتان en_us/ar_sa وأي محتوى
│       └── icon.png              # أيقونة مولّدة قابلة لإعادة الإنتاج
├── tools/
│   ├── smod.py                   # CLI الموحّدة: new · list · icon · check · build · pin · catalog
│   ├── test_tooling.py           # اختبارات معزولة للقوالب والفاحص والبناء والفهرس
│   ├── make_icon.py              # غلاف توافق للأمر القديم
│   └── render_banner.py          # سكربت اختياري لبانر المستودع (Pillow للمشرف فقط)
├── build_smod.py                 # غلاف توافق للأمر القديم
├── dist/                         # حزم <id>.smod الجاهزة + mods.json (فهرس آلي ببصمات SHA-256)
├── MODS.md                       # الفهرس التفصيلي المولّد لكل المودات
├── docs/                         # البانر، دليل إضافة مود، وملاحظات المحرك
└── .github/                      # Mods CI + قوالب Issues (فكرة مود / بلاغ خطأ) + قالب PR
```

---

## 🤝 المساهمة واقتراح مود

- لديك فكرة مود للهاتف؟ افتح **[💡 فكرة مود جديد](https://github.com/markosbin4u/Mod-starling-/issues/new?template=mod_idea.yml)**.
- وجدت مشكلة في مود أو أثناء Compile؟ افتح **[🐞 بلاغ مشكلة](https://github.com/markosbin4u/Mod-starling-/issues/new?template=bug_report.yml)** مع نسخة Starling وموديل هاتفك.
- تضيف موداً؟ اتبع **[docs/ADD_MOD.md](docs/ADD_MOD.md)** وقائمة الفحص في **[قالب الـ PR](.github/PULL_REQUEST_TEMPLATE.md)**، مع احترام رخص أي مود مرجعي ونسب العمل لأصحابه.

الرخصة: **[MIT](LICENSE)** لكود المودات والأدوات في هذا المستودع.  
مشروع مستقل غير رسمي: غير تابع لـ Mojang أو Microsoft ولا لفريق Starling/Sunrise، ولا يحتوي على ملفات اللعبة.

---

<a id="english"></a>
## English

**Starling Mods Workshop** is a bilingual (Arabic / English) collection of **Starling Preview** mods (Sunrise engine, **Minecraft: Java Edition 26.3** on Android) plus stdlib-only tooling to build, validate, package, and index future `.smod` mods.

### Published mods
See **[MODS.md](MODS.md)** or the table above:
- **Infinite Villager Trades** (`infinite_trades` v0.1.0, Native) — unlimited villager & wandering trader trades, no demand price hikes (Hero of the Village / curing discounts kept), and previously locked offers restock on click. Tested on **Starling Preview 8** (`preview-2026.12.05`) on Android ARM64 via Compile v2.

### Install on Android
Download a `.smod` from the table → open it with **Starling Preview** → enable it in **Options > Mods**. For **Native** mods, tap **Compile**, wait for the per-mod library build, and **restart the game** (recompile after each Starling APK update; ARM64 required). **Content** mods need no Compile. These packages target **Starling Preview**, not stable 0.9.0 (Horizon `.hmod`).

### Add the next mod (Python 3.11+, zero pip dependencies)
```bash
python3 tools/smod.py new my_mod --name "My Mod" --type native   # or --type content
python3 tools/test_tooling.py
python3 tools/smod.py check --all
python3 tools/smod.py build --all
python3 tools/smod.py catalog
```

For native mods on a PC with Rust 1.95+ and `cargo sunrise-mod`, also run `cd mods/<id> && cargo test && cargo sunrise-mod check && cargo sunrise-mod build`. Full guide: **[docs/ADD_MOD.md](docs/ADD_MOD.md)** · engine & Compile v2 notes: **[docs/ENGINE_NOTES.md](docs/ENGINE_NOTES.md)** · machine-readable index: **[`dist/mods.json`](dist/mods.json)**.

License: **[MIT](LICENSE)**. Unofficial community project; not affiliated with Mojang, Microsoft, or the Starling/Sunrise authors.
