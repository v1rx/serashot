class UploadFailure extends Error { constructor(message){super(message);this.name="UploadFailure";} }
async function copyCanvas(canvas) {const {invoke}=window.__TAURI__.core;const ctx=canvas.getContext('2d'),bytes=ctx.getImageData(0,0,canvas.width,canvas.height).data;let binary='';for(let i=0;i<bytes.length;i+=8192)binary+=String.fromCharCode(...bytes.subarray(i,i+8192));await invoke('copy_image',{data:btoa(binary),width:canvas.width,height:canvas.height});}
async function completeCapture(canvas,config) {
 const { invoke }=window.__TAURI__.core;
 if(config.localSave)await invoke('save_local_capture',{data:canvas.toDataURL('image/png').split(',')[1]});
 if(config.enabled){const data=canvas.toDataURL('image/png').split(',')[1];let link;try{link=await invoke('upload_image',{settings:config,data,test:false});}catch(error){throw new UploadFailure(String(error));}await invoke('copy_text',{text:link});return `Uploaded and copied: ${link}`;}
 await copyCanvas(canvas);return 'Image copied to clipboard.';
}

// Capture windows may close as soon as the screenshot has a durable queue copy.
async function queueCapture(canvas,config){
 if(!config.enabled)return completeCapture(canvas,config);
 const {invoke}=window.__TAURI__.core;const data=canvas.toDataURL('image/png').split(',')[1];
 if(config.localSave)await invoke('save_local_capture',{data});
 try{await invoke('enqueue_capture_upload',{settings:config,data});}catch(error){throw new UploadFailure(String(error));}
 return 'Screenshot queued for upload.';
}
