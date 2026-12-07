# Infinite Villager Trades (`infinite_trades`)

مود **Native** خفيف لـ **Starling Preview** يجعل المقايضة مع القرويين والتاجر المتجول **بلا حدود وبدون انتظار إعادة التعبئة**، مع الحفاظ على خصومات بطل القرية وعلاج القروي الزومبي.

> **⬇️ التحميل:** [`dist/infinite_trades.smod`](../../dist/infinite_trades.smod) · **النوع:** Native (Compile v2) · **الهدف:** Starling Preview 8 (`26.3`) · **الحالة:** ✅ مُجرّب على أندرويد ARM64.

---

## ✨ المميزات | Features

- **مقايضة لا نهائية / Never out of stock:** يُصفَّر عداد الاستخدام `uses` بعد كل صفقة، بما في ذلك كل تكرار داخل نقرة أخذ الحزمة الكاملة (Shift-click / throw-all).
- **لا غلاء مع تكرار الطلب / No demand markup:** يُصفَّر `demand` فلا يرتفع السعر عند تكرار الصفقة، بينما تبقى خصومات `special_price_diff` (بطل القرية وعلاج الزومبي) كما هي.
- **فتح الصفقات المقفلة مسبقاً / Restock on click:** الضغط باليد اليمنى على القروي يعيد تعبئة عروضه المقفلة قبل فتح نافذة التداول — يشمل العروض التي نفدت قبل تثبيت المود.
- **التاجر المتجول / Wandering Trader:** مدعوم اختيارياً.
- **بدون عبء لكل إطار أو Tick:** لا يستخدم أي خطاف `tick` أو `frame`؛ يعمل فقط عند التفاعل مع التاجر أو إتمام المقايضة، ويحترم إيقاف المود من قائمة المودات فوراً عبر `host.on("infinite_trades")`.

## 📱 التثبيت على الهاتف | Install on Android

1. حمّل **`infinite_trades.smod`** وافتحه من التنزيلات أو مدير الملفات باختيار **Open with → Starling Preview**.
2. افتح عالماً واذهب إلى **Options > Mods** وتأكد أن **Infinite Villager Trades** مفعّل.
3. اضغط **Compile** في أعلى صفحة المودات وانتظر اكتمال البناء (يتطلب إنترنت وهاتف **ARM64**؛ إن كان الخادم مشغولاً جرّب **Use GitHub (slower)**).
4. **أعد تشغيل اللعبة** لتحميل `libinfinite_trades.so`.
5. بعد أي تحديث لتطبيق Starling Preview، اضغط **Compile** مرة أخرى ثم أعد التشغيل.

> هذا المود لنسخ **Starling Preview** المبنية على Sunrise (`.smod`)، وليس للنسخة المستقرة `0.9.0` المبنية على Horizon (`.hmod`).

## ⚙️ الإعدادات | Settings

من **Options > Mods > Infinite Villager Trades > Config** (تترجم تلقائياً للعربية `ar_sa` أو الإنجليزية `en_us`):

| المفتاح | الافتراضي | الوظيفة |
| --- | :---: | --- |
| `infinite_uses` | ✅ | منع نفاد الصفقات بإعادة `uses = 0` بعد كل مقايضة (وإصلاح `max_uses < 1`) |
| `no_demand_markup` | ✅ | تصفير `demand` لمنع غلاء التكرار مع حفظ الخصومات |
| `unlock_on_interact` | ✅ | إعادة تعبئة كل العروض المقفلة عند الضغط باليد الرئيسية على التاجر |
| `wandering_trader` | ✅ | تطبيق القواعد نفسها على التاجر المتجول |

## 🛠️ الفحص والبناء من جذر المستودع | Check & build

```bash
# بدون Rust: فحص الحزمة والترجمتين والأيقونة والمراجع ثم تعبئة dist/infinite_trades.smod
python3 tools/smod.py check infinite_trades
python3 tools/smod.py build infinite_trades

# اختبار المنطق والفحص الرسمي على كمبيوتر يحتوي Rust 1.95+ و cargo-sunrise-mod
cd mods/infinite_trades
cargo test
cargo sunrise-mod check
cargo sunrise-mod build
```

## 🔧 الخطافات المستخدمة | Hooks used

- `register`: تسجيل مفاتيح الإعدادات الأربعة (`OnceLock<SettingKey>`) ضمن فئة واحدة مع تلميحات مترجمة.
- `trade_with_villager` (`&mut dyn ServerHost`): يعدّل لقطة العرض بعد كل عملية أخذ (`event.offer.uses` / `demand`)، وتلتزم اللعبة التعديل قبل التكرار التالي لنفس النقرة.
- `entity_interact` (`HostSide::Server`، `Hand::Main`): يقرأ العروض عبر `host.merchant(...)` ويكتب العروض المقفلة فقط عبر `merchant.set_offer(...)` ثم يعيد `None` ليكمل التفاعل الطبيعي وفتح النافذة.

الرخصة: [MIT](../../LICENSE).
