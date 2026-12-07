# ملاحظات محرك Starling / Sunrise للمطورين | Engine Notes

خلاصة عملية موثقة من كود `starling-client/starling` عند وسم **`preview-2026.12.05`** (`7a34d592d5da792abe8a003eaab564f2711a83fb`) لاستخدامها في المودات القادمة.

## 1. مصفوفة النسخ والصيغ | Version matrix

| النسخة | المحرك | صيغة المود | أداة الكمبيوتر | البناء على الهاتف |
| --- | --- | --- | --- | --- |
| **Starling Preview 8+** | Sunrise (تفريع Horizon) — Minecraft Java **26.3** | `.smod` (`sunrise-mod.toml`, API `0.2`) | `cargo sunrise-mod` | Content: بدون بناء · Native: **Compile v2** لمكتبة `lib<id>.so` (ARM64) |
| **Starling 0.9.0 (Stable)** | Horizon + نظام Horizon mods | `.hmod` / `.smod` متبنّى | أدوات Horizon | مسار مختلف؛ مودات هذا المستودع تستهدف **Preview** |

عند الاستيراد عبر **Open with Starling Preview** (`crates/sunrise-client/src/import.rs`):
- الحزمة ذات `[native]` + مصدر تُصنّف `Kind::NativeMod` وتُنسخ إلى `sunrise-native-mods/<id>.hnmod` مع رسالة: `compile it in Options > Mods`.
- مود المحتوى يُنسخ إلى `sunrise-mods/<title>.smod` ويُفعّل من **Options > Mods** (أو عند إنشاء عالم جديد إن كان يضيف بلوكات/عناصر).
- `AndroidManifest.xml` يعلن دعم فتح `*.smod` و`*.hnmod` و`*.starling` من مدير الملفات أو المتصفح.

## 2. كيف يعمل Compile v2 على الهاتف؟

المصادر: `crates/sunrise-client-gameplay/src/game/starling/native_builds.rs` و`tools/android_native_sdk.py`.

1. يقرأ اللانشر الحزم المفعّلة عبر `sunrise_mod_package::index::native::Bundle::read`.
2. يفحص متجر البناء (`starling-client/mod-builds`) بحثاً عن مكتبة لنفس commit الخاص بالـ APK؛ وإن لم توجد يطلب من خدمة البناء بناءها (مع خيار **Use GitHub (slower)**).
3. على الخادم (`android_native_sdk.py stage_package`) للمود بدون جداول `[native.mixin/module/bridge/loop]`:
   - يُفكّ في `native-mods-build/<id>/`.
   - يتحقق من `id` وفق `[a-z0-9][a-z0-9_]{0,63}` ووجود `[native]`.
   - يعيد كتابة `Cargo.toml` ليصبح `smod-<id>` بنوع `dylib`، ويستبدل مسار `sunrise-mod-api` بمسار `crates/sunrise-mod-api` الخاص بنفس البناء.
   - يبحث `hooks_path` عن `#[mod_api::sunrise_mod]`؛ وجوده في `src/lib.rs` يعطي `crate::hooks`.
   - يحوّل `#![forbid(unsafe_code)]` إلى `#![deny(unsafe_code)]` (`entry_allowed`) ثم يلحق `mod starling_native_entry;`.
   - يحسب `package_digest` (SHA-256 لكل اسم ملف + طوله `u64` little-endian + محتواه، مرتبة بالاسم) ضمن هوية المكتبة؛ لذلك **أي تغيير في ملفات الحزمة (حتى `README.md` الداخلي) ينتج مكتبة جديدة**.
4. تُنزّل `lib<id>.so` مع فك الحزمة كاملة في `native-libs/sunrise-native-mods/<id>/` (بهذا تصل `assets/<id>/lang/*.json` إلى شاشة الإعدادات)، وتُحمّل عند **إعادة تشغيل اللعبة** فقط.
5. أي APK جديد يغيّر commit البناء، فيلزم **Compile** جديد.

## 3. قواعد الحزمة التي يفرضها `tools/smod.py`

من `docs/modding/src/reference/manifest.md` و`crates/sunrise-mod-package`:
- `.smod` هو ZIP (Stored أو Deflate)، مسارات `/` نسبية بلا `\` أو `:` أو `..`، بلا روابط رمزية أو بت تنفيذ أو ملفات تختلف بحالة الأحرف فقط.
- تُرفض الملفات التنفيذية والثنائية الجاهزة (`ELF`, `MZ`, Mach-O, `ar`, `wasm`, shebang `#!`).
- `api = "0.2"` و`capabilities = ["registries"]` يضيفهما الباني إلى جذر `sunrise-mod.toml` إن لم يكتبهما المؤلف، تماماً كما يفعل `cargo sunrise-mod build`.
- `id` بصيغة `[a-z0-9_]{1,64}` ويطابق اسم مجلد `mods/<id>` في هذه الورشة؛ `version` كامل `MAJOR.MINOR.PATCH`.
- `[native]` يتطلب `game` و`sunrise` بصيغة 40 خانة hex (و`mixins` اختياري 40 hex).
- `icon.png`: PNG مربع غير صفري حتى **512×512** وحتى **256 KiB** (أيقوناتنا 128×128 وأقل من 2 KiB).
- `[runtime]`: ملفات غير قابلة للتعديل داخل `runtime/` مثبتة ببصمة **SHA-512** في الـ manifest؛ يتحقق منها الفاحص.
- `mod.json` و`.gitignore` و`target/` و`.sunrise/` والملفات المخفية خاصة بالمستودع ولا تدخل الحزمة.

## 4. فحوصات المحتوى والترجمة في هذه الورشة

- يفكّ الفاحص كل JSON تحت `assets/` و`data/`، ويتتبع المراجع داخل مساحات أسماء المود: `blockstates → models`، `models → parent/textures`، `items → models`، نتائج ومكوّنات الوصفات الشائعة، مداخل `minecraft:item` في الغنائم، وقيم تاغات `block`/`item`.
- معيار الورشة الافتراضي (`"require_bilingual": true` في `mod.json`): تطابق مفاتيح `en_us.json` و`ar_sa.json` وعدم وجود نص فارغ، مع تنبيه لأي بلوك/عنصر يفتقد اسماً بالعربية أو الإنجليزية.
- مفاتيح `SettingSpec` النصية في `src/lib.rs` يجب أن توجد في `en_us.json`.

## 5. نمط مفيد: تعديل سلوك كائن بدون Mixins

مود `infinite_trades` مثال مرجعي:
- خطاف حدث واحد (`trade_with_villager`) لتعديل لقطة الحدث مباشرة (`event.offer`).
- خطاف تفاعل على الجهة الخادمة فقط (`entity_interact` مع `HostSide::Server` و`Hand::Main`) لتنظيف حالة محفوظة قديمة قبل فتح الواجهة ثم إرجاع `None` لإكمال سلوك Vanilla.
- مفاتيح إعدادات محفوظة في `OnceLock<SettingKey>` مع `#[derive(Default)]` وقراءة آمنة عبر دالة عامة `<H: Host + ?Sized>` لتفادي أي اعتماد على تحويل المؤشرات بين الـ traits.
- منطق نقي (`Stock`, `Rules`, `tune_after_trade`) مختبر بـ `cargo test` دون الحاجة إلى مقابض اللعبة أو `__private`.

## روابط مرجعية رسمية (ضمن مستودع Starling)

- دليل صنّاع المودات: `docs/creators/mods.md` و`docs/creators/api-changes.md`
- كتاب Sunrise modding: `docs/modding/src/SUMMARY.md`
- الخطافات والمضيف: `docs/modding/src/start/writing-hooks.md`
- الإعدادات: `docs/modding/src/how-to/mod-settings.md`
- الحزمة والـ manifest: `docs/modding/src/reference/manifest.md`
- المودات البرمجية على الهاتف: `docs/starling-native-mods.md`
