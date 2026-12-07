# إضافة مود جديد إلى الورشة | Adding a New Mod

هذا الدليل هو المسار القياسي لأي مود قادم في المستودع بحيث يظهر في الفهرس، ويُبنى بنفس القواعد، ويعمل على **Starling Preview** بدون إعادة اختراع الإعدادات في كل مرة.

---

## 1. اختر نوع المود | Pick the mod kind

| النوع | متى تختاره؟ | على الهاتف |
| --- | --- | --- |
| **Content** (`--type content`) | بلوكات، عناصر، أطعمة، وصفات، غنائم (Loot)، نماذج وقوام — بيانات `data/` و`assets/` فقط | يعمل على كل الهواتف المدعومة **بدون Compile** |
| **Native** (`--type native`) | أوامر، تعديل سلوك القرويين/الكائنات، أحداث اللاعب، إعدادات حية، منطق لا تعبّر عنه البيانات | يتطلب **ARM64** والضغط على **Compile** بعد التثبيت وبعد كل تحديث للتطبيق |

> القاعدة الذهبية من دليل Starling: إن كان **Content** يكفي فاستخدمه؛ لا يحتاج ترجمة ولا يتأثر بتغيّر أسماء الـ Hooks بين التحديثات.

---

## 2. أنشئ الهيكل بأمر واحد | Scaffold in one command

يتطلب **Python 3.11+** فقط (بدون `pip install`):

```bash
# مود برمجي Native مع إعداد Enabled مترجم، اختبار وحدة، أيقونة وصفحة README
python3 tools/smod.py new quick_heal \
  --name "Quick Heal" \
  --type native \
  --theme ruby \
  --summary-ar "شفاء وتغذية فورية عبر أمر بسيط مع مفتاح تفعيل." \
  --summary-en "Instant heal and feed with a live enable toggle."

# أو مود محتوى Content جاهز ببلوك جمشت مضيء + وصفة + غنيمة + تاغ الفأس
python3 tools/smod.py new glow_decor \
  --name "Glow Decor" \
  --type content \
  --theme amethyst \
  --summary-ar "بلوكات جمشت مضيئة قابلة للتصنيع." \
  --summary-en "Craftable glowing amethyst building blocks."
```

ما الذي يُنشأ تلقائياً تحت `mods/<id>/`؟
- `sunrise-mod.toml` مثبّت على النسخة في [`starling.json`](../starling.json) (لـ Native).
- `Cargo.toml` + `src/lib.rs` مع `#[mod_api::sunrise_mod]` واختبار `#[cfg(test)]` (لـ Native).
- `assets/<id>/lang/en_us.json` و`ar_sa.json` متطابقان.
- `icon.png` بحجم 128×128 (أيقونة حروف بأسلوب بكسل حسب `--theme`).
- `mod.json` لبيانات الفهرس (الوصفان، الوسوم، الحالة، مواصفات الأيقونة).
- `README.md` خاص بالمود يُدرج داخل الحزمة أيضاً.

---

## 3. عدّل المود وصفحة بياناته | Edit & describe

في `mods/<id>/mod.json`:
- `summary_ar` و`summary_en`: يظهران في جدول `README.md` وفي `MODS.md`.
- `status`: اتركه `"experimental"` حتى تجربه على الهاتف، ثم غيّره إلى `"tested"` واملأ `tested_on` (مثلاً: `"Starling Preview 8 — Redmi Note 13, Android 15, ARM64"`).
- `icon`: إما `"monogram"` (`text` حرفان + `theme`) أو `"sprite"` (شبكة 16×16 مخصصة كما في `mods/infinite_trades/mod.json`). أعد توليد الأيقونة بعد تعديلها:
  ```bash
  python3 tools/smod.py icon <id>
  ```

قواعد مهمة عند كتابة Native:
- ضع **`impl Hooks` الوحيد الموسوم بـ `#[mod_api::sunrise_mod]` في جذر `src/lib.rs`** واكتب فقط الدوال التي تحتاجها؛ لا تكتب `hooks()` بنفسك.
- استورد من `mod_api` فقط، ولا تعتمد على حزم اللعبة الداخلية، ولا تستخدم `mod_api::__private` في كود المود.
- حافظ على السطر الدقيق في `Cargo.toml`:
  `sunrise-mod-api = { path = ".sunrise/sdk/api/crates/sunrise-mod-api" }`
- اقرأ `host.on("<id>")` أول كل خطاف ليحترم المود إيقافه من قائمة المودات قبل إعادة الـ Compile.
- افصل القرارات في دوال نقية واختبرها بـ `cargo test` بدون مقابض اللعبة (انظر `Stock` و`tune_after_trade` في `infinite_trades`).
- للهاتف: لا تخصم ذاكرة ولا تفتح ملفات/شبكة داخل خطافات `tick` أو `frame`، وقسّم المسح الثقيل على عدة Ticks.

---

## 4. افحص وابنِ وحدّث الفهرس | Check, build, catalog

```bash
python3 tools/test_tooling.py                 # اختبارات الأدوات والقوالب (16+ اختباراً معزولاً)
python3 tools/smod.py check --all             # فحص كل المودات
python3 tools/smod.py build <id>              # ينتج dist/<id>.smod بشكل حتمي (Reproducible)
python3 tools/smod.py catalog                 # يحدّث جدول README.md + MODS.md + dist/mods.json
```

عند إصدار تعديل على مود موجود: ارفع `version` في `mods/<id>/sunrise-mod.toml` (SemVer مثل `0.1.1`) ثم أعد `build` و`catalog`. يبقى رابط `dist/<id>.smod` ثابتاً ويقدّم أحدث نسخة.

### فحص Rust الكامل على الكمبيوتر (اختياري لكن موصى به لـ Native)
مع Rust 1.95+ وأداة `cargo sunrise-mod` المطابقة للبناء:
```bash
cd mods/<id>
cargo test
cargo sunrise-mod check
cargo sunrise-mod build
```
فاحص `tools/smod.py` يتحقق من بنية الحزمة والمراجع والترجمة والتوافق مع تجهيز Compile v2، لكنه لا يستبدل مترجم `rustc`؛ أول ترجمة كاملة على الهاتف تتم عبر **Compile**.

---

## 5. التجربة على الهاتف والنشر | Test & publish

1. انقل `dist/<id>.smod` إلى الهاتف وافتحه مع **Starling Preview**.
2. فعّله في **Options > Mods**؛ لـ Native اضغط **Compile** ثم أعد التشغيل.
3. فعّل **Stats overlay** وجرّب 10 دقائق على هاتف متوسط بجانب عالم بدون المود.
4. حدّث `status = "tested"` و`tested_on` في `mod.json` ثم شغّل `catalog`.
5. عند النشر في Discord (`#p-mods`) اذكر: الوصف، **Native أم Content**، نسخة Starling، موديل الهاتف، الرابط، الرخصة (MIT)، ولقطات شاشة — وإن كان منقولاً من مود آخر فاذكر صاحبه ورخصته.

---

## 6. عند صدور Starling Preview جديد | New Starling Preview build

1. راجع `docs/creators/api-changes.md` في مستودع Starling الجديد وعدّل كود الـ Hooks إن لزم.
2. حدّث `starling.json` وكل مودات Native دفعة واحدة بأمر `pin` (الـ SHA هو commit وسم الإصدار في `starling-client/starling`):
   ```bash
   python3 tools/smod.py pin \
     --commit <40-hex-sha> \
     --game 26.3 \
     --tag preview-YYYY.MM.DD \
     --release-name "Starling Preview 9"
   ```
3. تحقق وأعد البناء والفهرسة:
   ```bash
   python3 tools/test_tooling.py
   python3 tools/smod.py check --all --strict-pin
   python3 tools/smod.py build --all
   python3 tools/smod.py catalog
   ```
4. بعد دمج الفرع في `main` لأول مرة، اجعل `"download_branch": "main"` في `starling.json` ثم شغّل `catalog` لتصبح كل روابط التحميل على `main`.

---

## English quick reference

- **Scaffold:** `python3 tools/smod.py new <id> --name "Name" --type native|content --theme emerald|ruby|sapphire|amethyst|gold|copper`
- **Validate:** `python3 tools/smod.py check --all [--strict-pin]`
- **Pack:** `python3 tools/smod.py build --all` → `dist/<id>.smod` (deterministic ZIP, derived `api = "0.2"`, `capabilities = ["registries"]`)
- **Index:** `python3 tools/smod.py catalog` → updates `README.md` (`<!-- MODS:START -->` block), `MODS.md`, and `dist/mods.json`; CI fails if they are stale.
- **Target pin:** `python3 tools/smod.py pin --commit <40-hex> --game <ver> --tag <tag> --release-name "Starling Preview N"` updates `starling.json` and every native mod's `[native]` table at once; then re-run check/build/catalog. `catalog` also verifies (and refreshes) `dist/<id>.smod` so `mods.json` never points at stale bytes.
