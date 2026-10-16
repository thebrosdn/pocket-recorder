// The page the recorder serves in Wi-Fi sync mode (captive sheet and Safari).
#pragma once

#include <pgmspace.h>

static const char PORTAL_HTML[] PROGMEM = R"html(<!doctype html>
<html lang="en"><head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<title>PocketRec</title>
<style>
:root{--bg:#f6f5f2;--card:#fff;--ink:#1c1b19;--mute:#6d6a64;--line:#e4e1da;--acc:#c2410c;--ok:#15803d}
@media(prefers-color-scheme:dark){:root{--bg:#141413;--card:#1f1e1c;--ink:#f1efe9;--mute:#a19d95;--line:#33312d;--acc:#fb923c;--ok:#4ade80}}
*{box-sizing:border-box}body{margin:0;background:var(--bg);color:var(--ink);font:16px/1.45 -apple-system,system-ui,sans-serif}
main{max-width:560px;margin:0 auto;padding:20px 16px 40px}
h1{font-size:22px;margin:4px 0 2px}.sub{color:var(--mute);font-size:14px;margin:0 0 16px}
.card{background:var(--card);border:1px solid var(--line);border-radius:14px;padding:14px 16px;margin:12px 0}
.warn{border-color:var(--acc)}.warn b{color:var(--acc)}
.url{font:600 18px ui-monospace,Menlo,monospace;user-select:all}
ul{list-style:none;margin:0;padding:0}li{display:flex;align-items:center;gap:12px;padding:10px 0;border-top:1px solid var(--line)}
li:first-child{border-top:0}li label{flex:1;display:flex;gap:12px;align-items:center}
input[type=checkbox]{width:22px;height:22px;accent-color:var(--acc)}
.meta{color:var(--mute);font-size:13px}a.dl{color:var(--acc);text-decoration:none;font-size:14px}
.btn{display:block;width:100%;text-align:center;border:0;border-radius:12px;padding:14px;font:600 16px system-ui;margin-top:10px;text-decoration:none}
.pri{background:var(--acc);color:#fff}.sec{background:transparent;color:var(--ink);border:1px solid var(--line)}
.btn[aria-disabled=true]{opacity:.4;pointer-events:none}
ol{padding-left:20px;margin:6px 0}.empty{color:var(--mute);text-align:center;padding:18px 0}
</style></head><body><main>
<h1>PocketRec</h1>
<p class="sub" id="sub">Connecting&hellip;</p>

<div class="card warn" id="cna" hidden>
<b>Saving files doesn't work in this pop-up.</b>
<ol><li>Tap <b>Done</b> at the top right.</li>
<li>Open <b>Safari</b> and go to:<br><span class="url">192.168.4.1</span></li></ol>
</div>

<div class="card">
<ul id="list"><li class="empty">Loading recordings&hellip;</li></ul>
</div>
<a class="btn pri" id="save" aria-disabled="true">Save selected as ZIP</a>
<button class="btn sec" id="del" aria-disabled="true">Delete selected from recorder</button>

<div class="card">
<b>After saving</b>
<ol><li>Switch your phone back to your normal Wi-Fi or mobile data.</li>
<li>Open the PocketRec app and tap <b>Import</b>.</li>
<li>Pick the ZIP from <b>Downloads</b>.</li></ol>
<a class="btn sec" id="app" hidden>Open the PocketRec app</a>
</div>
</main>
<script>
const ua=navigator.userAgent,$=s=>document.querySelector(s);
if(/iPhone|iPad|iPod/.test(ua)&&!/Safari\//.test(ua))$('#cna').hidden=false;
let files=[],rate=16000;
const mb=b=>(b/1048576).toFixed(b<1048576*10?1:0)+' MB';
const dur=s=>{s=Math.max(0,Math.round(s));const h=s/3600|0,m=s/60%60|0,x=s%60;return(h?h+':'+String(m).padStart(2,'0'):m)+':'+String(x).padStart(2,'0')};
function picked(){return files.filter(f=>$('#c_'+f.name.slice(3,7)).checked).map(f=>f.name)}
function update(){const p=picked(),q=p.length===files.length?'':'?f='+p.join(',');
const s=$('#save');s.href='/api/zip'+q;s.setAttribute('aria-disabled',!p.length);s.setAttribute('download','');
s.textContent=p.length?`Save ${p.length} recording${p.length>1?'s':''} as ZIP`:'Save selected as ZIP';
$('#del').setAttribute('aria-disabled',!p.length)}
async function load(){
const info=await (await fetch('/api/info')).json();rate=info.sampleRate;
$('#sub').textContent=`${info.ssid} · ${mb(info.used)} of ${mb(info.total)} used`;
if(info.webapp){const a=$('#app');a.href=info.webapp;a.hidden=false}
files=await (await fetch('/api/list')).json();
const ul=$('#list');ul.innerHTML='';
if(!files.length)ul.innerHTML='<li class="empty">No recordings on the card.</li>';
for(const f of files){const li=document.createElement('li'),id=f.name.slice(3,7);
li.innerHTML=`<label><input type="checkbox" id="c_${id}" checked><span>${f.name.slice(0,7)}<br><span class="meta">${dur((f.size-44)/rate/2)} · ${mb(f.size)}</span></span></label><a class="dl" href="/rec/${f.name}" download>WAV</a>`;
ul.appendChild(li)}
ul.onchange=update;update()}
$('#del').onclick=async()=>{const p=picked();if(!p.length)return;
if(!confirm(`Delete ${p.length} recording${p.length>1?'s':''} from the recorder? Only do this after you've imported them.`))return;
await fetch('/api/delete?f='+p.join(','),{method:'POST'});load()};
load().catch(()=>{$('#sub').textContent='Could not reach the recorder.'});
</script></body></html>)html";
