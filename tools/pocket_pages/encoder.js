/* Runs inside an isolated Worker. Never fetches or uploads selected audio. */
importScripts('vendor/ffmpeg-core.js', 'vendor/fflate.js');
const LIMIT = 170;
const FORMAT = 'mp3,wav,ogg,flac,aac,mov,m4a,mp4,3gp,3g2,mj2,matroska,webm,aiff';
let engine;
function json(value){return fflate.strToU8(JSON.stringify(value));}
function wavFrames(data) {
  const view = new DataView(data.buffer, data.byteOffset, data.byteLength);
  for (let i = 12; i + 8 <= data.length;) {
    const size = view.getUint32(i + 4, true);
    if (view.getUint32(i) === 0x64617461) return Math.min(size,data.length-i-8)/2;
    i += 8 + size + (size & 1);
  }
  return 0;
}
self.onmessage = async ({data:{audio,title}}) => {
  try {
    if (!(audio instanceof ArrayBuffer) || !audio.byteLength || audio.byteLength > 30*1024*1024) throw Error('اختر ملفًا حتى 30 ميغابايت.');
    self.postMessage({stage:'تحميل محرّك الصوت…'});
    if (!engine) engine = await createFFmpegCore();
    const fs = engine.FS;
    for (const path of ['source','track.wav','track.ogg']) { try { fs.unlink(path); } catch {} }
    fs.writeFile('source',new Uint8Array(audio));
    self.postMessage({stage:'جارٍ تحويل الصوت…'});
    let rc = engine.exec('-loglevel','error','-protocol_whitelist','file','-format_whitelist',FORMAT,'-i','source','-map','0:a:0','-map_metadata','-1','-t',String(LIMIT+1),'-ac','1','-ar','44100','-c:a','pcm_s16le','track.wav');
    engine.reset();
    if (rc) throw Error('تعذر قراءة الملف. جرّب MP3 أو WAV.');
    const frames = wavFrames(fs.readFile('track.wav'));
    if (!frames || frames > LIMIT*44100) throw Error('اختر مقطعًا لا يتجاوز دقيقتين و50 ثانية.');
    rc = engine.exec('-loglevel','error','-i','track.wav','-c:a','libvorbis','-q:a','4','track.ogg');
    engine.reset();
    if (rc) throw Error('فشل إنشاء الصوت.');
    const ogg = fs.readFile('track.ogg');
    for (const path of ['source','track.wav','track.ogg']) fs.unlink(path);
    const zip = fflate.zipSync({
      'pack.mcmeta':json({pack:{description:`Pocket Discs • ${title}`,min_format:[97,0],max_format:[97,1]}}),
      'assets/minecraft/sounds.json':json({'music_disc.13':{replace:true,sounds:[{name:'minecraft:pocket_discs/track',stream:true}]}}),
      'assets/minecraft/sounds/pocket_discs/track.ogg':ogg
    });
    self.postMessage({zip},[zip.buffer]);
  } catch (e) { self.postMessage({error:e.message || 'تعذر التحويل.'}); }
};
