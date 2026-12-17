'use strict';
const $ = id => document.getElementById(id);
const audio = $('audio'), title = $('title'), convert = $('convert'), status = $('status'), progress = $('progress');
let track, trackUrl, packUrl, worker, timeout;
function say(text, error=false){status.textContent=text;status.classList.toggle('error',error);}
function pick(file) {
  if (!file || worker) return;
  if (!file.size || file.size>30*1024*1024){say('اختر ملفًا غير فارغ حتى 30 ميغابايت.',true);return;}
  track=file;audio.pause();if(trackUrl) URL.revokeObjectURL(trackUrl);
  trackUrl=URL.createObjectURL(file);audio.src=trackUrl;
  title.value=file.name.replace(/\.[^.]+$/,'').slice(0,80)||'أسطوانتي';
  $('previewTitle').textContent=title.value;$('fileLabel').textContent=file.name;
  $('result').hidden=true;convert.disabled=false;$('play').disabled=false;say('');
}
$('file').onchange = e => pick(e.target.files[0]);
for (const kind of ['dragover','dragleave','drop']) $('drop').addEventListener(kind,e=>{
  e.preventDefault();$('drop').classList.toggle('hover',kind==='dragover');if(kind==='drop')pick(e.dataTransfer.files[0]);
});
title.oninput=()=>{$('previewTitle').textContent=title.value||'أسطوانة بلا اسم';$('result').hidden=true;};
$('play').onclick=()=>{if(audio.paused) audio.play().catch(()=>say('المتصفح لا يدعم معاينة هذا الملف، جرّب تحويله.',true));else audio.pause();};
for(const e of ['play','pause','ended']) audio.addEventListener(e,()=>{document.body.classList.toggle('playing',!audio.paused);$('play').textContent=audio.paused?'▶ اسمع المعاينة':'Ⅱ إيقاف مؤقت';});
function cleanup(){clearTimeout(timeout);worker?.terminate();worker=undefined;convert.disabled=false;title.disabled=false;progress.hidden=true;document.body.classList.remove('busy');}
$('form').onsubmit=async e=>{
  e.preventDefault();if(!track||worker)return;
  $('result').hidden=true;convert.disabled=title.disabled=true;progress.hidden=false;document.body.classList.add('busy');
  try {
    worker=new Worker('encoder.js');
    worker.onerror=()=>{cleanup();say('تعذر تشغيل محرك الصوت في المتصفح.',true);};
    worker.onmessage=({data})=>{
      if(data.stage){say(data.stage);return;}
      cleanup();if(data.error){say(data.error,true);return;}
      if(packUrl)URL.revokeObjectURL(packUrl);
      packUrl=URL.createObjectURL(new Blob([data.zip],{type:'application/zip'}));
      $('download').href=packUrl;$('result').hidden=false;$('download').focus();say('');
    };
    timeout=setTimeout(()=>{cleanup();say('التحويل أخذ وقتًا طويلًا. جرّب مقطعًا أقصر.',true);},180000);
    const bytes=await track.arrayBuffer();worker?.postMessage({audio:bytes,title:title.value.trim()},[bytes]);
  }catch{cleanup();say('تعذر تحويل الملف.',true);}
};
$('copy').onclick=async()=>{try{await navigator.clipboard.writeText('/give @s minecraft:music_disc_13');say('تم نسخ الأمر.');}catch{say('انسخ الأمر الظاهر يدويًا.');}};
