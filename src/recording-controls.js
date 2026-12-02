const {invoke}=window.__TAURI__.core;
let startedAt=0,busy=false,recording=false;
const start=document.getElementById('recordStart'),stop=document.getElementById('recordStop'),cancel=document.getElementById('recordCancel'),timer=document.getElementById('recordTimer');
function updateTimer(){if(!recording)return;const seconds=Math.floor((performance.now()-startedAt)/1000),hours=Math.floor(seconds/3600),minutes=Math.floor(seconds/60)%60,rest=seconds%60;timer.textContent=(hours?`${String(hours).padStart(2,'0')}:`:'')+`${String(minutes).padStart(2,'0')}:${String(rest).padStart(2,'0')}`;}
setInterval(updateTimer,250);
start.onclick=async()=>{if(busy)return;busy=true;start.disabled=stop.disabled=cancel.disabled=true;try{await invoke('start_region_recording');recording=true;startedAt=performance.now();timer.classList.add('active');stop.disabled=cancel.disabled=false;}catch(error){start.disabled=cancel.disabled=false;await invoke('show_capture_error',{message:String(error)}).catch(()=>{});}finally{busy=false;}};
async function finish(command){if(busy)return;busy=true;start.disabled=stop.disabled=cancel.disabled=true;try{await invoke(command);}catch(error){console.error('Could not finish recording:',error);}}
stop.onclick=()=>finish('stop_region_recording');
cancel.onclick=()=>finish(recording?'cancel_region_recording':'cancel_recording_selection');
document.addEventListener('keydown',e=>{if(e.key==='Escape')cancel.click();});
