const {invoke}=window.__TAURI__.core;
const win=window.__TAURI__.window.getCurrentWindow();
const buttons=[...document.querySelectorAll('button')];
let pending=false;
let existingUrl='';
async function choose(choice){if(pending)return;pending=true;buttons.forEach(button=>button.disabled=true);try{await invoke('resolve_conflict',{choice});}catch(error){document.getElementById('error').textContent=String(error);buttons.forEach(button=>button.disabled=false);pending=false;}}
document.getElementById('cancel').onclick=()=>choose('cancel');
document.getElementById('close').onclick=()=>choose('cancel');
document.getElementById('rename').onclick=()=>choose('rename');
document.getElementById('overwrite').onclick=()=>choose('overwrite');
document.getElementById('copyUrl').onclick=async()=>{const button=document.getElementById('copyUrl');button.disabled=true;try{await invoke('copy_text',{text:existingUrl});button.textContent='Copied';document.getElementById('error').textContent='';setTimeout(()=>{button.textContent='Copy URL';},1800);}catch(error){document.getElementById('error').textContent=`Could not copy URL: ${error}`;}finally{if(!pending)button.disabled=false;}};
document.addEventListener('keydown',event=>{if(event.key==='Escape'){event.preventDefault();choose('cancel');}});
function showPreview(info){const status=document.getElementById('previewStatus'),fallback=document.getElementById('previewFallback');const ext=info.name.split('.').pop().toLowerCase();const isImage=['png','jpg','jpeg','gif','webp','bmp','avif'].includes(ext),isVideo=['mp4','webm','m4v'].includes(ext);if(!isImage&&!isVideo){status.textContent='Preview unavailable for this file';return;}const media=document.getElementById(isImage?'previewImage':'previewVideo');const url=new URL(info.url);url.searchParams.set('serashot_preview',Date.now().toString());const show=()=>{media.hidden=false;fallback.hidden=true;status.textContent='Preview from public URL';};media.onerror=()=>{media.hidden=true;fallback.hidden=false;status.textContent='Preview unavailable';};if(isVideo){media.onloadedmetadata=()=>{try{media.currentTime=Math.min(0.1,media.duration||0);}catch(_){}};media.onloadeddata=show;}else{media.onload=show;}media.src=url.href;}
(async()=>{try{const info=await invoke('conflict_filename');existingUrl=info.url;const target=document.getElementById('filename');target.textContent=info.name;target.title=info.name;showPreview(info);await win.show();await win.setFocus();document.getElementById('rename').focus();}catch(_){await win.close();}})();
