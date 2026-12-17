'use strict';
const $ = id => document.getElementById(id);
const [audio,file,title,slug,convert,status,progress,result] = ['audio','file','title','slug','convert','status','progress','result'].map($);
const sets = {
 en:{eyebrow:'THE JUKEBOX WORKSHOP',headline:'Put it on <em>vinyl.</em>',intro:'Turn a track from your phone into a Minecraft music disc. Pick a label, make it yours, then drop it into a jukebox.',preview:'DISC PREVIEW',listen:'Preview audio',pause:'Pause',side:'SIDE A / PERSONAL CUT',untitled:'Untitled disc',new:'NEW RECORD',make:'Make a disc',choose:'Choose an audio file',formats:'MP3 · WAV · M4A · OGG · FLAC',browse:'Browse',title:'DISC TITLE',id:'DISC ID',color:'LABEL COLOR',convert:'Create my disc',ready:'Your disc is ready',download:'Download .smod',install:'Open the file with Starling, reopen your world, and find the disc in Creative.',limit:'Up to 10 minutes per disc',privacy:'Converts on this device in local mode',hosted:'In this preview, the audio is sent to the temporary conversion server.',footer:'Unofficial Minecraft tool · No native Compile required',copy:'Copy',copied:'Command copied.',upload:'Sending audio…',working:'Pressing your disc…',error:'Conversion failed. Check your file and try again.',size:'Choose a nonempty audio file under 100 MiB.',playError:'This browser cannot preview that audio format. Conversion may still work.',service:'Cannot reach the conversion service. Start Studio with FFmpeg.'},
 ar:{eyebrow:'ورشة أسطوانات ماينكرافت',headline:'حوّلها إلى <em>أسطوانة.</em>',intro:'اختر أغنية أو تسجيلًا من هاتفك. سمِّ الأسطوانة، اختر لونها، وشغّلها في الـJukebox داخل ماينكرافت.',preview:'معاينة الأسطوانة',listen:'اسمع المعاينة',pause:'إيقاف مؤقت',side:'الوجه أ / أسطوانتي',untitled:'أسطوانة بلا اسم',new:'أسطوانة جديدة',make:'اصنع أسطوانتك',choose:'اختر ملفًا صوتيًا',formats:'MP3 · WAV · M4A · OGG · FLAC',browse:'تصفّح',title:'اسم الأسطوانة',id:'معرّف القرص',color:'لون الملصق',convert:'اصنع الأسطوانة',ready:'أسطوانتك جاهزة',download:'تحميل .smod',install:'افتح الملف بـStarling وأعد فتح العالم. ستجد الأسطوانة في قائمة الإبداع.',limit:'حتى 10 دقائق لكل أسطوانة',privacy:'التحويل محلي على جهازك عند التشغيل المحلي',hosted:'في هذه المعاينة يُرسل الصوت لخادم التحويل المؤقت.',footer:'أداة غير رسمية لماينكرافت · لا تحتاج Compile',copy:'نسخ',copied:'تم نسخ الأمر.',upload:'جارٍ إرسال الصوت…',working:'جارٍ تجهيز أسطوانتك…',error:'فشل التحويل. تأكد من الملف وحاول مجددًا.',size:'اختر ملفًا صوتيًا غير فارغ أصغر من 100 ميغابايت.',playError:'متصفحك لا يشغّل هذا النوع للمعاينة، لكن ما زال ممكنًا تحويله.',service:'خدمة التحويل غير متاحة. شغّل Studio مع FFmpeg.'}
};
let lang = 'en', selected = null, color = 'amber', trackUrl, packUrl, busy = false, hosted = false, connected = false;
const t = key => sets[lang][key];
function sync() {
  convert.disabled = !selected || busy || !connected;
  $('play').disabled = !selected;
  $('previewTitle').textContent = title.value.trim() || t('untitled');
  $('privacy').textContent = t(hosted ? 'hosted' : 'privacy');
  $('playmark').textContent = audio.paused ? '▶' : 'Ⅱ';
  $('listenText').textContent = t(audio.paused ? 'listen' : 'pause');
  document.body.classList.toggle('playing', !audio.paused);
  document.body.classList.toggle('busy', busy);
}
function message(text = '', error = false) { status.textContent = text; status.classList.toggle('error', error); }
function clearResult() { if (packUrl) URL.revokeObjectURL(packUrl); packUrl = undefined; result.hidden = true; }
function setLanguage(next) {
  lang = next;
  document.documentElement.lang = lang; document.documentElement.dir = lang === 'ar' ? 'rtl' : 'ltr';
  $('language').textContent = lang === 'ar' ? 'English' : 'العربية';
  for (const node of document.querySelectorAll('[data-k]')) node.textContent = t(node.dataset.k);
  document.querySelector('h1').innerHTML = t('headline'); // Only fixed, local translation strings.
  title.placeholder = lang === 'ar' ? 'مثال: رحلة الليل' : 'e.g. Midnight Ride';
  if (selected) refreshFile();
  sync();
}
function refreshFile() {
  $('fileLabel').textContent = selected.name;
  $('fileDetails').textContent = `${(selected.size / (1024 * 1024)).toFixed(2)} MiB`;
}
function pick(f) {
  if (!f || busy) return;
  if (f.size === 0 || f.size > 100 * 1024 * 1024) { message(t('size'),true); return; }
  audio.pause(); if (trackUrl) URL.revokeObjectURL(trackUrl);
  selected = f; trackUrl = URL.createObjectURL(f); audio.src = trackUrl;
  // Titles keep their original writing system; IDs are canonical Minecraft paths.
  const stem = f.name.replace(/\.[^.]+$/, '').slice(0,80);
  const hint = stem.normalize('NFKD').toLowerCase().replace(/[^a-z0-9]+/g,'_').replace(/^[^a-z]+|_+$/g,'').slice(0,20);
  title.value = stem || t('untitled');
  slug.value = hint || `track_${crypto.getRandomValues(new Uint32Array(1))[0].toString(36)}`;
  refreshFile(); clearResult(); message(); sync();
}
$('language').addEventListener('click', () => setLanguage(lang === 'ar' ? 'en' : 'ar'));
file.addEventListener('change', () => { pick(file.files[0]); file.value = ''; });
for (const kind of ['dragover','dragleave','drop']) $('drop').addEventListener(kind, e => {
  e.preventDefault(); $('drop').classList.toggle('hover', kind === 'dragover');
  if (kind === 'drop') pick(e.dataTransfer.files[0]);
});
for (const el of [title,slug]) el.addEventListener('input', () => { if (!busy) clearResult(); sync(); });
$('colors').addEventListener('click', e => {
  const button = e.target.closest('button[data-color]'); if (!button || busy) return;
  color = button.dataset.color;
  for (const b of $('colors').children) b.setAttribute('aria-pressed', String(b === button));
  document.documentElement.style.setProperty('--disc', getComputedStyle(button).getPropertyValue('--sw'));
  clearResult();
});
$('play').addEventListener('click', async () => {
  if (!audio.paused) { audio.pause(); return; }
  try { await audio.play(); } catch { message(t('playError'),true); }
});
for (const kind of ['play','pause','ended']) audio.addEventListener(kind,sync);
$('form').addEventListener('submit', e => {
  e.preventDefault(); if (!selected || busy || !connected) return;
  const id = slug.value, query = new URLSearchParams({id,title:title.value.trim(),color});
  clearResult(); busy = true; title.disabled = slug.disabled = file.disabled = true;
  progress.hidden = false; progress.value = 0; progress.max = 1; message(t('upload')); sync();
  const request = new XMLHttpRequest();
  request.open('POST', `convert?${query}`); request.responseType = 'blob'; request.timeout = 420000;
  request.setRequestHeader('Content-Type','application/octet-stream');
  request.upload.onprogress = e => { if (e.lengthComputable) progress.value = e.loaded/e.total; };
  request.upload.onload = () => { progress.removeAttribute('value'); message(t('working')); };
  function done() { busy = false; title.disabled = slug.disabled = file.disabled = false; progress.hidden = true; sync(); }
  request.onerror = request.ontimeout = () => { done(); message(t('error'),true); };
  request.onload = async () => {
    done();
    if (request.status !== 200) {
      let reason = ''; try { reason = JSON.parse(await request.response.text()).error; } catch { /* Non-JSON proxy error */ }
      message(reason ? `${t('error')} ${reason}` : t('error'),true); return;
    }
    packUrl = URL.createObjectURL(request.response);
    $('download').href = packUrl; $('download').download = `pocket_discs_${id}.smod`;
    $('command').textContent = `/give @s pocket_discs_${id}:disc`;
    result.hidden = false; message(); $('download').focus();
  };
  request.send(selected);
});
$('copy').addEventListener('click', async () => {
  try { await navigator.clipboard.writeText($('command').textContent); message(t('copied')); }
  catch { const range=document.createRange(); range.selectNodeContents($('command')); const sel=getSelection(); sel.removeAllRanges(); sel.addRange(range); }
});
setLanguage(navigator.language.toLowerCase().startsWith('ar') ? 'ar' : 'en');
fetch('status').then(r => r.json()).then(s => { connected = s.ready; hosted = s.preview; if (!connected) message(t('service'),true); sync(); }).catch(() => message(t('service'),true));
