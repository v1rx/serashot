const {invoke,convertFileSrc}=window.__TAURI__.core;
const $=id=>document.getElementById(id),video=$('video'),start=$('start'),end=$('end');
let path='',duration=0,busy=false,frameRate=0,activeHandle=start;
const time=value=>{const whole=Math.floor(value),h=Math.floor(whole/3600),m=Math.floor(whole/60)%60,s=whole%60;return(h?`${h}:`:'')+`${String(m).padStart(2,'0')}:${String(s).padStart(2,'0')}.${String(Math.floor((value%1)*1000)).padStart(3,'0')}`;};
function refresh(){const a=Number(start.value),b=Number(end.value);$('startTime').textContent=time(a);$('endTime').textContent=time(b);$('selectionDuration').textContent=`${time(b-a)} selected`;const selection=$('timelineSelection');selection.style.left=`${duration?a/duration*100:0}%`;selection.style.right=`${duration?(1-b/duration)*100:0}%`;}
function setBusy(value){busy=value;for(const id of ['finish','cancel','start','end','previousFrame','nextFrame'])$(id).disabled=value||(!duration&&(id==='finish'||id==='start'||id==='end'||id==='previousFrame'||id==='nextFrame'))||(!frameRate&&(id==='previousFrame'||id==='nextFrame'));}
function releaseVideo(){video.pause();video.removeAttribute('src');video.load();}
function restoreVideo(){video.src=convertFileSrc(path);video.load();}
video.addEventListener('loadedmetadata',()=>{if(!Number.isFinite(video.duration)||video.duration<=0){$('status').textContent='The recording could not be read.';return;}const first=!duration;duration=video.duration;start.max=end.max=String(duration);if(first){start.value='0';end.value=String(duration);}setBusy(false);refresh();});
video.addEventListener('error',()=>{if(!busy)$('status').textContent='Could not load the recording preview.';});
function selectHandle(handle){activeHandle=handle;start.classList.toggle('active',handle===start);end.classList.toggle('active',handle===end);$('startLabel').classList.toggle('active',handle===start);$('endLabel').classList.toggle('active',handle===end);}
for(const handle of [start,end]){handle.addEventListener('focus',()=>selectHandle(handle));handle.addEventListener('pointerdown',()=>selectHandle(handle));}
selectHandle(start);
start.addEventListener('input',()=>{selectHandle(start);const max=Math.max(0,Number(end.value)-(frameRate?Math.min(0.05,1/frameRate):0.05));start.value=String(Math.min(Number(start.value),max));video.currentTime=Number(start.value);refresh();});
end.addEventListener('input',()=>{selectHandle(end);const min=Math.min(duration,Number(start.value)+(frameRate?Math.min(0.05,1/frameRate):0.05));end.value=String(Math.max(Number(end.value),min));video.currentTime=Number(end.value);refresh();});
video.addEventListener('timeupdate',()=>{if(video.currentTime>=Number(end.value)&&!video.paused){video.pause();video.currentTime=Number(end.value);}});
video.addEventListener('play',()=>{if(video.currentTime<Number(start.value)||video.currentTime>=Number(end.value))video.currentTime=Number(start.value);});
function stepFrame(direction){if(busy||!frameRate||!duration)return;video.pause();const frame=Math.round(Number(activeHandle.value)*frameRate)+direction;activeHandle.value=String(Math.max(0,Math.min(duration,frame/frameRate)));activeHandle.dispatchEvent(new Event('input'));}
$('previousFrame').onclick=()=>stepFrame(-1);
$('nextFrame').onclick=()=>stepFrame(1);
$('finish').onclick=async()=>{if(busy||!duration)return;const a=Number(start.value),trimEnd=Math.max(0,duration-Number(end.value));setBusy(true);$('status').textContent='Preparing video…';releaseVideo();try{await invoke('finish_video_editor',{start:a,trimEnd});}catch(error){$('status').textContent=String(error);restoreVideo();setBusy(false);}};
$('cancel').onclick=async()=>{if(busy)return;setBusy(true);releaseVideo();try{await invoke('cancel_video_editor');}catch(error){$('status').textContent=String(error);restoreVideo();setBusy(false);}};
setBusy(false);invoke('video_editor_frame_rate').then(value=>{frameRate=value;setBusy(busy);}).catch(error=>{$('status').textContent=String(error);});invoke('video_editor_source').then(value=>{path=value;restoreVideo();}).catch(error=>{$('status').textContent=String(error);});
