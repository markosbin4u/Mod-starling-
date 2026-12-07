# Infinite Villager Trades — مود المقايضة اللامحدودة مع القرويين

مود **Native** خفيف لـ **Starling Preview** (محرك Sunrise / ماين كرافت Java 26.3 على أندرويد) يجعل التداول مع القرويين والتاجر المتجول **بلا حدود وبدون انتظار إعادة التعبئة**.

> **الملف الجاهز للتثبيت:** [`dist/infinite_trades.smod`](dist/infinite_trades.smod) (حوالي 5.5 كيلوبايت فقط).

---

## ✨ المميزات

1. **مقايضة لا نهائية (بدون علامة X الحمراء):** يُعاد ضبط عداد الاستخدام `uses` إلى الصفر بعد كل عملية مقايضة — حتى أثناء أخذ حزمة كاملة دفعة واحدة (Shift-click / الضغط المطوّل) — فلا تنفد التداولات أبداً.
2. **منع غلاء الأسعار مع كثرة الطلب:** يُصفّر `demand` بعد كل مقايضة حتى لا يرفع القروي السعر عند تكرار نفس الصفقة، **مع الإبقاء على خصومات بطل القرية وعلاج القروي الزومبي** (`special_price_diff`) دون مساس.
3. **تعبئة فورية عند الضغط على القروي:** بمجرد الضغط باليد اليمنى على قروي، تُفتح جميع صفقاته المقفلة قبل ظهور نافذة التداول — يشمل ذلك القرويين الذين نفدت صفقاتهم **قبل** تثبيت المود.
4. **دعم التاجر المتجول:** يعمل اختيارياً على Wandering Trader أيضاً.
5. **واجهة إعدادات بالعربية والإنجليزية:** كل ميزة يمكن تشغيلها أو إيقافها مباشرة من داخل اللعبة بدون تعديل ملفات.

---

## 📱 التثبيت على الهاتف (Starling Preview)

المتطلبات: **Starling Preview** (تم التطوير والفحص على `Preview 8` — `preview-2026.12.05`) على هاتف **أندرويد 64-bit (ARM64)**.

1. حمّل ملف **[`dist/infinite_trades.smod`](dist/infinite_trades.smod)** على هاتفك.
2. افتح الملف من **التنزيلات** أو **مدير الملفات** واختر **فتح باستخدام Starling Preview** (Open with).
   - سيظهر إشعار: `Native mod "infinite_trades" added: compile it in Options > Mods`.
   - *طريقة بديلة:* انسخ الملف يدوياً إلى مجلد اللعبة `StarlingPreview/sunrise-native-mods/` (بامتداد `.smod` أو `.hnmod`).
3. افتح عالماً ثم اذهب إلى **Options > Mods** وتأكد أن **Infinite Villager Trades** مفعّل.
4. اضغط زر **Compile** في أعلى صفحة المودات وانتظر اكتمال البناء:
   - في أول مرة قد يستغرق إيقاظ خادم البناء حوالي دقيقة ثم بناء المكتبة `libinfinite_trades.so` الخاصة بنسختك.
   - إذا كان الخادم مشغولاً يمكنك اختيار **Use GitHub (slower)**.
5. **أعد تشغيل اللعبة** بعد انتهاء الـ Compile حتى تُحمّل المكتبة الجديدة.
6. اضغط على أي قروي وابدأ المقايضة بلا حدود! 🎉

### ⚙️ الإعدادات داخل اللعبة
من **Options > Mods > Infinite Villager Trades > Config** (تظهر بالعربية عند اختيار لغة اللعبة العربية):

| المفتاح | الافتراضي | الوظيفة |
| --- | --- | --- |
| `infinite_uses` — مقايضة لا نهائية | ✅ مفعّل | منع نفاد الصفقات بإعادة العداد للصفر بعد كل مقايضة |
| `no_demand_markup` — منع غلاء الأسعار | ✅ مفعّل | إلغاء زيادة السعر الناتجة عن تكرار الطلب مع حفظ الخصومات |
| `unlock_on_interact` — تعبئة فورية عند الضغط | ✅ مفعّل | فتح الصفقات المقفلة مسبقاً فور الضغط على القروي |
| `wandering_trader` — تضمين التاجر المتجول | ✅ مفعّل | تطبيق نفس المميزات على التاجر المتجول |

> **ملاحظة بعد تحديث Starling:** كل تحديث جديد للـ APK يتطلب الضغط على **Compile** مرة أخرى من **Options > Mods** ثم إعادة التشغيل.

---

## 🛠️ البناء من المصدر والتعديل

### 1. تعبئة `.smod` بدون Rust (بايثون فقط — Python 3.11+)
يفحص السكربت `build_smod.py` صحة الحزمة، والـ manifest، والأيقونة، وقواعد مسارات ZIP، وتطابق جميع مفاتيح الترجمة بين العربية والإنجليزية، ثم يبني الحزمة النهائية:

```bash
python3 build_smod.py
# الناتج: dist/infinite_trades.smod
```

لإعادة توليد الأيقونة `icon.png` (128×128 بكسل-آرت):

```bash
python3 tools/make_icon.py
```

### 2. الفحص والبناء الرسمي على الكمبيوتر (Rust 1.95+)
مع أداة [`cargo sunrise-mod`](https://github.com/starling-client/starling/blob/preview-2026.12.05/docs/modding/src/start/install-tool.md):

```bash
cd infinite_trades
cargo sunrise-mod check      # فحص الـ manifest والمراجع والـ API
cargo test                   # تشغيل اختبارات المنطق (5 اختبارات)
cargo sunrise-mod build      # بناء وفحص الكود ثم تعبئة target/sunrise-mod/infinite_trades.smod
```

عند الانتقال لنسخة أحدث من Sunrise/Starling على الكمبيوتر:
```bash
cargo sunrise-mod pin <commit-sha>
```

### هيكل المشروع
```text
├── build_smod.py                      # فحص وتعبئة الحزمة بدون اعتماديات خارجية
├── dist/infinite_trades.smod          # الحزمة الجاهزة للتثبيت على الهاتف
├── tools/make_icon.py                 # مولّد أيقونة المود (PNG ببايثون فقط)
└── infinite_trades/
    ├── sunrise-mod.toml               # هوية المود وتثبيت نسخة Preview 8
    ├── Cargo.toml                     # الاعتماد الوحيد: sunrise-mod-api (بدون مكتبات خارجية)
    ├── icon.png                       # الأيقونة (128×128)
    ├── src/lib.rs                     # الخطافات + الإعدادات + اختبارات الوحدة
    └── assets/infinite_trades/lang/
        ├── ar_sa.json                 # ترجمة واجهة الإعدادات بالعربية
        └── en_us.json                 # ترجمة واجهة الإعدادات بالإنجليزية
```

---

## 🔧 كيف يعمل تقنياً؟

يستخدم المود واجهة `mod_api::Hooks` الرسمية لـ Sunrise بدون أي `mixins`، ما يجعله يعمل عبر **Compile v2** السريع في Starling Preview (مكتبة مستقلة `libinfinite_trades.so`):

- **`trade_with_villager`** (`ServerHost`): خطاف غير قابل للإلغاء يُستدعى بعد كل عملية أخذ من نتيجة المقايضة، وتُطبَّق تعديلاته على العرض الحي قبل التكرار التالي لنفس النقرة. يضبط `offer.uses = 0` و`offer.demand = 0` (ويصلح `max_uses` إن كان أقل من 1).
- **`entity_interact`** (`HostSide::Server`، اليد الرئيسية `Hand::Main` فقط): قبل أن تفتح اللعبة نافذة التداول، يقرأ عروض التاجر عبر `host.merchant(...)` ويعيد ضبط أي عرض مقفل أو مرتفع الطلب عبر `merchant.set_offer(...)`، ثم يعيد `None` ليكمل التفاعل الطبيعي وفتح النافذة.
- **أداء الهاتف:** لا يستخدم المود أي خطاف `tick` أو `frame`؛ لا يعمل إلا لحظة الضغط على القروي أو إتمام المقايضة، ويحترم مفتاح إيقاف المود `host.on("infinite_trades")` فوراً.

---

## English Summary

**Infinite Villager Trades** is a lightweight Sunrise native mod (`.smod`) for **Starling Preview 8** (Minecraft Java 26.3 on Android):

- Villager and wandering trader offers never run out of stock (`uses` resets to `0` after every take, including multi-take clicks).
- Repeated trading never inflates prices (`demand = 0`), while Hero of the Village / curing discounts (`special_price_diff`) are preserved.
- Right-clicking a merchant instantly restocks offers that were locked before the mod was installed.
- Four live toggles under **Options > Mods > Infinite Villager Trades > Config**, localized in English and Arabic.

**Install:** open `dist/infinite_trades.smod` with Starling Preview → enable it in **Options > Mods** → tap **Compile** → restart the game (requires ARM64 Android).

**Pack without Rust:** `python3 build_smod.py` (Python 3.11+). **Verify on PC:** `cd infinite_trades && cargo sunrise-mod check && cargo test && cargo sunrise-mod build`.

License: [MIT](LICENSE).
