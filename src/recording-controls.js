const {invoke}=window.__TAURI__.core;
let startedAt=performance.now(),offset=0;
function updateTimer(){const seconds=Math.floor((offset+performance.now()-startedAt)/1000),hours=Math.floor(seconds/3600),minutes=Math.floor(seconds/60)%60,rest=seconds%60;document.getElementById('recordTimer').textContent=(hours?`${String(hours).padStart(2,'0')}:`:'')+`${String(minutes).padStart(2,'0')}:${String(rest).padStart(2,'0')}`;}
invoke('recording_elapsed').then(ms=>{offset=ms;startedAt=performance.now();updateTimer();}).catch(()=>{});updateTimer();setInterval(updateTimer,250);
let busy=false;
async function finish(command){if(busy)return;busy=true;document.querySelectorAll('button').forEach(button=>button.disabled=true);try{await invoke(command);}catch(error){await invoke('show_capture_error',{message:String(error)});}}
document.getElementById('recordStop').onclick=()=>finish('stop_region_recording');
document.getElementById('recordCancel').onclick=()=>finish('cancel_region_recording');
