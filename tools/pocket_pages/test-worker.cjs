const fs=require('node:fs'),vm=require('node:vm'),path=require('node:path');
const root=path.resolve(process.argv[2]);let finished=false;
const box={console,URL,TextEncoder,TextDecoder,WebAssembly,Uint8Array,ArrayBuffer,DataView,Response,setTimeout,clearTimeout,performance,fetch:async p=>new Response(fs.readFileSync(path.join(root,new URL(p).pathname)),{headers:{'Content-Type':'application/wasm'}}),location:{href:'https://example.test/encoder.js'}};
box.self=box;box.postMessage=o=>{if(o.zip){fs.writeFileSync(process.argv[4],o.zip);finished=true;}if(o.error){console.error(o.error);process.exitCode=1;finished=true;}if(o.stage)console.log(o.stage);};const ctx=vm.createContext(box);
box.importScripts=(...paths)=>{for(const p of paths)vm.runInContext(fs.readFileSync(path.join(root,p),'utf8'),ctx);};
vm.runInContext(fs.readFileSync(path.join(root,'encoder.js'),'utf8'),ctx);
const source=Uint8Array.from(fs.readFileSync(process.argv[3]));box.onmessage({data:{audio:source.buffer,title:'Test'}}).then(()=>{if(!finished)process.exitCode=1;});
