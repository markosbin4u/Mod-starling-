## ملخص التغيير | Summary

<!-- ماذا أُضيف أو تغيّر؟ بالعربية أو الإنجليزية. -->

## نوع التغيير | Type of change

- [ ] مود جديد | New mod (`mods/<id>/`)
- [ ] تحديث مود قائم | Update existing mod (bump `version` in `sunrise-mod.toml`)
- [ ] تحسين أدوات أو توثيق | Tooling / docs / repo polish

## قائمة الفحص | Checklist

- [ ] `python3 tools/test_tooling.py` ينجح محلياً.
- [ ] `python3 tools/smod.py check --all` ينجح بدون أخطاء.
- [ ] شغّلت `python3 tools/smod.py build --all && python3 tools/smod.py catalog` وأرفقت تحديث `dist/` و`README.md` و`MODS.md`.
- [ ] الترجمتان `en_us.json` و`ar_sa.json` متطابقتان في المفاتيح.
- [ ] لم أضف ملفات تنفيذية جاهزة (`.so`/`.jar`/`.class`) أو `.sunrise/` أو `target/` إلى Git.
- [ ] للمودات الجديدة: ذكرتُ نسخة Starling وموديل الهاتف اللذين جرّبتُ عليهما في `mod.json` (أو أبقيتُ `status = "experimental"`).
- [ ] لأي منقول من مود آخر: رخصته تسمح بذلك مع نسب العمل لصاحبه.

## كيف جرّبته على الهاتف؟ | Phone testing

- **Starling build:** `preview-YYYY.MM.DD`
- **Phone / Android / ABI:**
- **Steps & result:**
