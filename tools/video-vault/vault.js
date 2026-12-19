'use strict';
const $ = id => document.getElementById(id);
const key = 'video-vault-v1';
let records;
try { records = JSON.parse(localStorage.getItem(key) || '[]'); if (!Array.isArray(records)) records = []; } catch { records = []; }
function save(next) {
  try { localStorage.setItem(key, JSON.stringify(next)); } catch { $('status').textContent = 'مساحة المتصفح ممتلئة أو التخزين غير متاح.'; return false; }
  records = next; render(); return true;
}
function web(value) { try { const u = new URL(value); return ['http:', 'https:'].includes(u.protocol) && !u.username && !u.password ? u : null; } catch { return null; } }
function source(u) {
  const h = u.hostname.replace(/^www\./, '');
  if (['youtube.com','m.youtube.com','youtu.be'].includes(h)) {
    const id = h === 'youtu.be' ? u.pathname.split('/')[1] : u.searchParams.get('v') || u.pathname.match(/^\/(?:shorts|embed)\/([^/]+)/)?.[1];
    if (/^[\w-]{11}$/.test(id || '')) return { embed: `https://www.youtube-nocookie.com/embed/${id}`, thumb: `https://i.ytimg.com/vi/${id}/hqdefault.jpg` };
  }
  if (['pornhub.com','m.pornhub.com'].includes(h)) {
    const id = u.searchParams.get('viewkey') || u.pathname.match(/^\/embed\/([^/]+)/)?.[1];
    if (/^[a-z\d_-]{1,80}$/i.test(id || '')) return { embed: `https://www.pornhub.com/embed/${id}`, metadataKey: id };
  }
  return /\.(mp4|webm|ogg)$/i.test(u.pathname) ? {direct:u.href} : {};
}
function button(label, fn) { const b = document.createElement('button'); b.textContent = label; b.addEventListener('click', fn); return b; }
function link(label,url) { const a=document.createElement('a'); a.className='action'; a.textContent=label; a.href=url; a.target='_blank'; a.rel='noopener noreferrer'; return a; }
function render() {
  $('videos').replaceChildren(); $('gallery').replaceChildren();
  for (const r of records) {
    const card = document.createElement('article'); const info=document.createElement('div'); info.className='info';
    const img=document.createElement('img'); img.loading='lazy'; img.referrerPolicy='no-referrer'; img.alt='';
    const empty=document.createElement('div'); empty.className='placeholder'; empty.textContent='▶';
    const u=web(r.url); const provider=u ? source(u) : {};
    const thumbnail=r.image || r.cover || web(r.thumb)?.href || provider.thumb;
    if (thumbnail) { img.src=thumbnail; img.onerror=()=>img.replaceWith(empty); card.append(img); } else card.append(empty);
    const heading=document.createElement('h3'); heading.textContent=r.title; info.append(heading);
    const actions=document.createElement('div'); actions.className='actions';
    if (u) {
      actions.append(link('المصدر',u.href));
      if(provider.embed || provider.direct) actions.append(button('شاهد هنا',()=>play(u,provider)));
      actions.append(button('نسخ لـ Dirpy',async()=>{ try { await navigator.clipboard.writeText(u.href); window.open('https://dirpy.com/','_blank','noopener,noreferrer'); $('status').textContent='تم نسخ الرابط. الصقه في Dirpy إن كان يدعمه.'; } catch { $('status').textContent='تعذّر النسخ تلقائيًا؛ انسخ الرابط من المصدر والصقه في Dirpy.'; } }));
      actions.append(button('استيراد غلاف',()=>{
        const input=document.createElement('input'); input.type='file'; input.accept='image/png,image/jpeg,image/webp,image/gif';
        input.onchange=()=>{const file=input.files[0]; if(!file)return;
          if(!/^image\/(png|jpeg|webp|gif)$/.test(file.type)||file.size>1500000){$('status').textContent='اختر صورة مدعومة بحجم لا يتجاوز 1.5 ميغابايت.';return;}
          const reader=new FileReader(); reader.onload=()=>save(records.map(entry=>entry.id===r.id?{...entry,cover:reader.result}:entry)); reader.readAsDataURL(file);
        }; input.click();
      }));
      if(provider.metadataKey) actions.append(button('جلب الغلاف',()=>fetchCover(r.id,provider.metadataKey)));
      actions.append(button('الصورة',()=>{const value=prompt('رابط مباشر للصورة المصغرة (اتركه فارغًا للإزالة)',r.thumb || ''); if(value===null)return; const t=web(value); if(value.trim()&&!t){$('status').textContent='رابط الصورة غير صالح.';return;} save(records.map(entry=>entry.id===r.id?{...entry,thumb:t?.href}:entry));}));
    }
    actions.append(button('حذف',()=>{if(confirm('حذف من المكتبة؟'))save(records.filter(entry=>entry.id!==r.id));}));
    info.append(actions); card.append(info); $(r.image?'gallery':'videos').append(card);
  }
}
function play(u,p) {
  $('original').href=u.href; const node=document.createElement(p.direct?'video':'iframe');
  if(p.direct){node.controls=true;node.src=p.direct;}else{node.title='مشغّل الفيديو';node.referrerPolicy='strict-origin-when-cross-origin';node.allowFullscreen=true;node.src=p.embed;}
  $('media').replaceChildren(node); $('player').showModal();
}
$('close').onclick=()=>$('player').close(); $('player').onclose=()=>$('media').replaceChildren();
$('add').onsubmit=async e=>{
  e.preventDefault(); const form=e.target; const u=web($('url').value); const t=web($('thumb').value);
  if(!u || ($('thumb').value && !t)){ $('status').textContent='استخدم رابط HTTP أو HTTPS صالحًا.';return; }
  const entry={id:crypto.randomUUID(),url:u.href,title:$('title').value.trim() || u.hostname,thumb:t?.href};
  if(!save([entry,...records])) return;
  form.reset(); $('status').textContent='تم حفظ الرابط.';
  const metadataKey=source(u).metadataKey;
  if(!metadataKey || t) return;
  await fetchCover(entry.id,metadataKey);
};
async function fetchCover(id,metadataKey) {
  $('status').textContent='جاري البحث عن الصورة المصغرة…';
  try {
    const response=await fetch(`/api/thumbnail/${encodeURIComponent(metadataKey)}`);
    if(!response.ok) throw new Error('Thumbnail request failed');
    const image=web((await response.json()).image);
    if(!image) throw new Error('No thumbnail');
    if(records.some(r=>r.id===id) && save(records.map(r=>r.id===id?{...r,thumb:image.href,cover:undefined}:r))) $('status').textContent='تم حفظ رابط الصورة المصغّرة.';
  } catch { $('status').textContent='لم يُرجع المصدر صورة. تقدر تستورد غلافًا من جهازك.'; }
}
$('open-generator').onclick=()=>{
  const frame=document.createElement('iframe'); frame.title='Perchance'; frame.referrerPolicy='no-referrer';
  frame.src='https://perchance.org/ai-text-to-image-generator';
  $('generator-frame').replaceChildren(frame); $('generator').showModal();
};
$('close-generator').onclick=()=>$('generator').close();
$('generator').onclose=()=>$('generator-frame').replaceChildren();
$('images').onchange=async e=>{ for(const file of e.target.files){ if(!/^image\/(png|jpeg|webp|gif)$/.test(file.type)||file.size>1500000){$('status').textContent='اختر صورة مدعومة بحجم لا يتجاوز 1.5 ميغابايت.';continue;} const reader=new FileReader(); reader.onload=()=>save([{id:crypto.randomUUID(),image:reader.result,title:file.name},...records]); reader.readAsDataURL(file); } e.target.value=''; };
render();
