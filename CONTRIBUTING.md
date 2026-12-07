# المساهمة | Contributing

أهلاً بك في ورشة مودات **Starling Preview**! المساهمات بالعربية أو الإنجليزية مرحّب بها.

- **اقتراح مود:** افتح **[Mod idea / فكرة مود](../../issues/new?template=mod_idea.yml)** واشرح كيف سيستخدمه اللاعب باللمس.
- **بلاغ خطأ:** افتح **[Bug report / بلاغ مشكلة](../../issues/new?template=bug_report.yml)** مع نسخة Starling Preview، موديل الهاتف، وإصدار المود.
- **إضافة أو تحديث مود:** اتبع دليل **[`docs/ADD_MOD.md`](docs/ADD_MOD.md)** ومرجع **[`docs/ENGINE_NOTES.md`](docs/ENGINE_NOTES.md)**.

## قبل فتح Pull Request

يتطلب الفحص **Python 3.11+** فقط (بدون أي حزم خارجية):

```bash
python3 tools/test_tooling.py
python3 tools/smod.py check --all
python3 tools/smod.py build --all
python3 tools/smod.py catalog --check   # أو شغّل catalog بدون --check ثم أضف الملفات
```

- عند تعديل مود منشور، ارفع `version` في `mods/<id>/sunrise-mod.toml` وفق SemVer.
- أبقِ الترجمتين `en_us.json` و`ar_sa.json` متطابقتين في المفاتيح.
- لا ترفع `.so` أو `.jar` أو `target/` أو `.sunrise/` إلى Git.
- للمودات البرمجية (Native): شغّل `cargo test && cargo sunrise-mod check` على الكمبيوتر إن توفّر Rust 1.95+، وجرّب **Compile** ثم اللعب على الهاتف قبل تغيير `status` إلى `"tested"`.
- احترم رخص أي مود مرجعي وانسب العمل لأصحابه.

بإرسال مساهمتك فأنت توافق على نشرها تحت رخصة **[MIT](LICENSE)**.
