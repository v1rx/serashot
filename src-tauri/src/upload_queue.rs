use std::{io::{Read,Seek,Write},path::PathBuf,sync::{Arc,Mutex,Condvar,atomic::{AtomicBool,AtomicU64,Ordering}},time::{SystemTime,UNIX_EPOCH}};
use serde::{Deserialize,Serialize};
use tauri::{Emitter,Manager,State};
use crate::sftp::{SftpSettings,UploadName};
static NEXT:AtomicU64=AtomicU64::new(0);
#[derive(Clone,Debug,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
struct Destination {host:String,port:u16,username:String,directory:String}
impl Destination {
 fn from_settings(s:&SftpSettings)->Self{let dir=s.directory.trim();Self{host:s.host.trim().to_lowercase(),port:s.port,username:s.username.clone(),directory:if dir=="/"{"/".into()}else{dir.trim_end_matches('/').to_owned()}}}
 fn accepts(&self,other:&Self)->bool{(self.host.is_empty()||self.host==other.host)&&(self.port==0||self.port==other.port)&&(self.username.is_empty()||self.username==other.username)&&(self.directory.is_empty()||self.directory==other.directory)}
}
#[derive(Clone,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct Job {id:String,name:String,size:u64,naming:UploadName,destination:Destination,status:String,error:String,percent:u8,attempt:u32,max_retries:u32}
#[derive(Default)] struct Queue {loaded:bool,jobs:Vec<Job>,cancellations:std::collections::HashMap<String,Arc<AtomicBool>>}
#[derive(Default)] pub struct UploadQueueState {queue:Mutex<Queue>,wake:Condvar}
fn folder()->Result<PathBuf,String>{let root=std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is unavailable")?;let path=PathBuf::from(root).join("Serashot").join("upload-queue");std::fs::create_dir_all(&path).map_err(|e|format!("Could not open upload queue: {e}"))?;Ok(path)}
fn path(id:&str)->Result<PathBuf,String>{if id.is_empty()||!id.bytes().all(|c|c.is_ascii_hexdigit()){return Err("Invalid queued upload ID".into())}Ok(folder()?.join(format!("{id}.data")))}
fn load(queue:&mut Queue)->Result<(),String>{if !queue.loaded{let mut jobs:Vec<Job>=crate::sftp::load_encrypted("upload-queue.bin")?.unwrap_or_default();let changed=recover_interrupted(&mut jobs);if changed{crate::sftp::save_encrypted_atomic("upload-queue.bin",&jobs)?}queue.jobs=jobs;queue.loaded=true;}Ok(())}
fn recover_interrupted(jobs:&mut [Job])->bool{let mut changed=false;for job in jobs{match job.status.as_str(){"uploading"|"retrying"=>{job.status="failed".into();job.error="Upload was interrupted. Check the server before retrying; it may already have completed.".into();job.percent=0;changed=true;},"queued"=>{job.status="failed".into();job.error="Upload was waiting when Serashot closed. Retry to resume.".into();job.percent=0;changed=true;},"preparing"=>{job.status="incomplete".into();job.error="Local copy was interrupted. Remove this item and add the original again.".into();job.percent=0;changed=true;},_=>{}}}changed}
const PRIORITY_LIMIT:u64=2*1024*1024;
fn is_turn(jobs:&[Job],id:&str)->bool{
 let Some(candidate)=jobs.iter().find(|job|job.id==id&&job.status=="queued") else{return false};
 let active=jobs.iter().filter(|job|matches!(job.status.as_str(),"uploading"|"retrying")).count();
 if active>=2{return false}
 if active==1{return candidate.size<PRIORITY_LIMIT&&jobs.iter().find(|job|job.status=="queued"&&job.size<PRIORITY_LIMIT).is_some_and(|job|job.id==id)}
 if let Some(small)=jobs.iter().find(|job|job.status=="queued"&&job.size<PRIORITY_LIMIT){return small.id==id}
 jobs.iter().find(|job|matches!(job.status.as_str(),"preparing"|"queued")).is_some_and(|job|job.id==id&&job.status=="queued")
}

fn save(queue:&Queue)->Result<(),String>{crate::sftp::save_encrypted_atomic("upload-queue.bin",&queue.jobs)}
fn changed(app:&tauri::AppHandle){let _=app.emit("upload-queue-changed",());}
fn display_name(name:&UploadName)->String{match name{UploadName::Original(name)=>name.clone(),UploadName::Random(ext)=>match ext.as_str(){"png"=>"Screenshot.png".into(),"mp4"=>"Recording.mp4".into(),"txt"=>"Clipboard.txt".into(),_=>format!("Upload.{ext}")}}}
pub(crate) struct PreparedUpload {id:String,naming:UploadName,size:u64}
pub(crate) fn start(app:tauri::AppHandle,settings:SftpSettings,input:impl Read+Seek,naming:UploadName,total:u64)->Result<String,String>{
 let prepared=prepare(&app,&settings,input,naming,total)?;run_prepared(app,settings,prepared)
}
pub(crate) fn prepare(app:&tauri::AppHandle,settings:&SftpSettings,mut input:impl Read+Seek,naming:UploadName,total:u64)->Result<PreparedUpload,String>{
 let stamp=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?.as_nanos();let id=format!("{:x}{:x}{:x}",stamp,std::process::id(),NEXT.fetch_add(1,Ordering::Relaxed));let file_path=path(&id)?;let flag=Arc::new(AtomicBool::new(false));
 let job=Job{id:id.clone(),name:display_name(&naming),size:total,naming:naming.clone(),destination:Destination::from_settings(&settings),status:"preparing".into(),error:String::new(),percent:0,attempt:0,max_retries:settings.upload.max_retries};
 {let state=app.state::<UploadQueueState>();let mut queue=state.queue.lock().map_err(|_|"Upload queue unavailable")?;load(&mut queue)?;queue.jobs.push(job);queue.cancellations.insert(id.clone(),flag.clone());if let Err(e)=save(&queue){queue.jobs.pop();queue.cancellations.remove(&id);return Err(format!("Could not save upload queue: {e}"))}}changed(&app);
 let result=(||->Result<u64,String>{
  let mut file=std::fs::OpenOptions::new().create_new(true).write(true).open(&file_path).map_err(|e|format!("Could not save upload for retry: {e}"))?;let mut buffer=vec![0u8;256*1024];let(mut size,mut last)=(0u64,0u8);
  loop{if flag.load(Ordering::Acquire){return Err(crate::sftp::UPLOAD_CANCELLED.into())}let n=input.read(&mut buffer).map_err(|e|format!("Could not read upload: {e}"))?;if n==0{break}file.write_all(&buffer[..n]).map_err(|e|format!("Could not save upload for retry: {e}"))?;size=size.saturating_add(n as u64);let value=if total==0{0}else{((size.min(total) as u128*100)/total as u128) as u8};if value!=last{last=value;percent(&app,&id,value);}}
  file.sync_all().map_err(|e|format!("Could not save upload for retry: {e}"))?;Ok(size)
 })();
 let size=match result{Ok(size)=>size,Err(error)=>{let _=std::fs::remove_file(&file_path);let state=app.state::<UploadQueueState>();if let Ok(mut q)=state.queue.lock(){if let Some(job)=q.jobs.iter_mut().find(|j|j.id==id){job.status="incomplete".into();job.error=if error==crate::sftp::UPLOAD_CANCELLED{"Cancelled before the local copy was ready. Remove this item to clear it.".into()}else{error.clone()};job.percent=0;}q.cancellations.remove(&id);let _=save(&q);state.wake.notify_all();}changed(&app);return Err(error)}};
 {let state=app.state::<UploadQueueState>();let mut q=state.queue.lock().map_err(|_|"Upload queue unavailable")?;let job=q.jobs.iter_mut().find(|j|j.id==id).ok_or("Upload no longer in queue")?;job.status="queued".into();job.percent=0;job.size=size;if let Err(error)=save(&q){if let Some(job)=q.jobs.iter_mut().find(|j|j.id==id){job.status="failed".into();job.error=format!("Could not save queue: {error}");}q.cancellations.remove(&id);state.wake.notify_all();drop(q);changed(&app);return Err(error)}state.wake.notify_all();}changed(&app);
 Ok(PreparedUpload{id,naming,size})
}
pub(crate) fn run_prepared(app:tauri::AppHandle,settings:SftpSettings,prepared:PreparedUpload)->Result<String,String>{
 wait_turn(&app,&prepared.id)?;execute(app,settings,prepared.id,prepared.naming,prepared.size)
}
fn wait_turn(app:&tauri::AppHandle,id:&str)->Result<(),String>{
 let state=app.state::<UploadQueueState>();let mut q=state.queue.lock().map_err(|_|"Upload queue unavailable")?;
 loop {
  let flag=q.cancellations.get(id).cloned().ok_or("Upload no longer in queue")?;
  if flag.load(Ordering::Acquire){if let Some(job)=q.jobs.iter_mut().find(|j|j.id==id){job.status="failed".into();job.error=crate::sftp::UPLOAD_CANCELLED.into();job.percent=0;}q.cancellations.remove(id);let saved=save(&q);state.wake.notify_all();drop(q);changed(app);saved?;return Err(crate::sftp::UPLOAD_CANCELLED.into())}
  if is_turn(&q.jobs,id){let job=q.jobs.iter_mut().find(|j|j.id==id).ok_or("Upload no longer in queue")?;job.status="uploading".into();if let Err(error)=save(&q){if let Some(job)=q.jobs.iter_mut().find(|j|j.id==id){job.status="failed".into();job.error=error.clone();}q.cancellations.remove(id);state.wake.notify_all();drop(q);changed(app);return Err(error)}state.wake.notify_all();drop(q);changed(app);return Ok(())}
  q=state.wake.wait(q).map_err(|_|"Upload queue unavailable")?;
 }
}

fn execute(app:tauri::AppHandle,settings:SftpSettings,id:String,naming:UploadName,size:u64)->Result<String,String>{
 let result=std::panic::catch_unwind(std::panic::AssertUnwindSafe(||{let file=std::fs::File::open(path(&id)?).map_err(|e|format!("Could not open queued upload: {e}"))?;crate::sftp::run_upload(settings,file,naming,false,Some((app.clone(),size)),Some(id.clone()))})).unwrap_or_else(|_|Err("Upload stopped unexpectedly; the local copy was kept.".into()));
 let state=app.state::<UploadQueueState>();let mut queue=state.queue.lock().map_err(|_|"Upload queue unavailable")?;load(&mut queue)?;queue.cancellations.remove(&id);
 match &result {Ok(_)=>{if let Some(index)=queue.jobs.iter().position(|j|j.id==id){let cleanup=path(&id).and_then(|file|{let _=app.asset_protocol_scope().forbid_file(&file);std::fs::remove_file(file).map_err(|e|e.to_string())});if let Err(error)=cleanup{let job=&mut queue.jobs[index];job.status="completed".into();job.error=format!("Uploaded, but the local queue copy could not be removed: {error}");let _=save(&queue);}else{let mut item=queue.jobs.remove(index);if save(&queue).is_err(){item.status="completed".into();item.error="Uploaded, but the queue could not be updated. Remove this item after checking the server.".into();queue.jobs.insert(index,item);let _=save(&queue);}}}},Err(error)=>{if let Some(job)=queue.jobs.iter_mut().find(|j|j.id==id){job.status="failed".into();job.error=error.clone();}let _=save(&queue);}}
 state.wake.notify_all();drop(queue);changed(&app);result
}
pub(crate) fn cancellation_flag(app:&tauri::AppHandle,id:&str)->Option<Arc<AtomicBool>>{app.state::<UploadQueueState>().queue.lock().ok().and_then(|q|q.cancellations.get(id).cloned())}
pub(crate) fn attach_cancellation(app:&tauri::AppHandle,id:&str,flag:Arc<AtomicBool>){if let Ok(mut q)=app.state::<UploadQueueState>().queue.lock(){q.cancellations.insert(id.to_owned(),flag);}}
pub(crate) fn percent(app:&tauri::AppHandle,id:&str,value:u8){if let Ok(mut q)=app.state::<UploadQueueState>().queue.lock(){if let Some(job)=q.jobs.iter_mut().find(|j|j.id==id){job.percent=value;}}changed(app);}
pub(crate) fn progress(app:&tauri::AppHandle,id:&str,value:u8,attempt:u32,max:u32,error:Option<&str>){if let Ok(mut q)=app.state::<UploadQueueState>().queue.lock(){if let Some(job)=q.jobs.iter_mut().find(|j|j.id==id){job.percent=value;job.attempt=attempt;job.max_retries=max;job.status=if error.is_some(){"retrying"}else{"uploading"}.into();job.error=error.unwrap_or("").into();}}changed(app);}
#[derive(Serialize)] pub struct QueuePreview { kind:String,value:String }
#[tauri::command] pub async fn preview_queued_upload(window:tauri::WebviewWindow,app:tauri::AppHandle,state:State<'_,UploadQueueState>,id:String)->Result<Option<QueuePreview>,String>{
 if window.label()!="main"{return Err("Invalid preview window".into())}
 let ext={let mut q=state.queue.lock().map_err(|_|"Upload queue unavailable")?;load(&mut q)?;let job=q.jobs.iter().find(|job|job.id==id).ok_or("Upload no longer in queue")?;job.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase()};let file=path(&id)?;
 if matches!(ext.as_str(),"png"|"jpg"|"jpeg"|"gif"|"webp"|"bmp"|"avif"|"mp4"|"webm"|"m4v") {if !file.is_file(){return Ok(None)}app.asset_protocol_scope().allow_file(&file).map_err(|e|format!("Could not open queued preview: {e}"))?;return Ok(Some(QueuePreview{kind:"asset".into(),value:file.to_string_lossy().into_owned()}))}
 if matches!(ext.as_str(),"mp3"|"flac") {return tauri::async_runtime::spawn_blocking(move||{let source=std::fs::File::open(file).map_err(|e|e.to_string())?;let mut data=Vec::new();source.take(8*1024*1024).read_to_end(&mut data).map_err(|e|e.to_string())?;Ok(crate::history::embedded_cover(&data).map(|value|QueuePreview{kind:"cover".into(),value}))}).await.map_err(|e|e.to_string())?}Ok(None)
}
#[tauri::command] pub fn list_upload_queue(state:State<'_,UploadQueueState>)->Result<Vec<Job>,String>{let mut q=state.queue.lock().map_err(|_|"Upload queue unavailable")?;load(&mut q)?;Ok(q.jobs.clone())}
#[tauri::command] pub fn cancel_queued_upload(app:tauri::AppHandle,state:State<'_,UploadQueueState>,id:String)->Result<(),String>{let q=state.queue.lock().map_err(|_|"Upload queue unavailable")?;let flag=q.cancellations.get(&id).ok_or("This upload is not active.")?;flag.store(true,Ordering::Release);state.wake.notify_all();drop(q);changed(&app);Ok(())}
#[tauri::command] pub fn remove_queued_upload(app:tauri::AppHandle,state:State<'_,UploadQueueState>,id:String)->Result<(),String>{let mut q=state.queue.lock().map_err(|_|"Upload queue unavailable")?;load(&mut q)?;let index=q.jobs.iter().position(|j|j.id==id).ok_or("Upload no longer in queue")?;if matches!(q.jobs[index].status.as_str(),"preparing"|"queued"|"uploading"|"retrying"){return Err("Cancel the upload before removing it.".into())}let file=path(&id)?;let removed=q.jobs.remove(index);if let Err(error)=save(&q){q.jobs.insert(index,removed);return Err(error)}let _=app.asset_protocol_scope().forbid_file(&file);if let Err(error)=std::fs::remove_file(file){if error.kind()!=std::io::ErrorKind::NotFound{q.jobs.insert(index,removed);let _=save(&q);return Err(format!("Could not remove queued file: {error}"))}}drop(q);changed(&app);Ok(())}
#[tauri::command] pub async fn retry_queued_upload(app:tauri::AppHandle,id:String)->Result<String,String>{
 let settings=crate::sftp::load_settings()?;let job={let state=app.state::<UploadQueueState>();let mut q=state.queue.lock().map_err(|_|"Upload queue unavailable")?;load(&mut q)?;let index=q.jobs.iter().position(|j|j.id==id).ok_or("Upload no longer in queue")?;let old=q.jobs[index].clone();if old.status!="failed"{return Err("This upload cannot be retried now.".into())}let destination=Destination::from_settings(&settings);if !old.destination.accepts(&destination){return Err("This upload belongs to a different SFTP destination. Restore its original settings to retry it.".into())}let job=&mut q.jobs[index];job.destination=destination;job.status="queued".into();job.error.clear();job.percent=0;job.attempt=0;let copy=job.clone();q.cancellations.insert(id.clone(),Arc::new(AtomicBool::new(false)));if let Err(error)=save(&q){q.jobs[index]=old;q.cancellations.remove(&id);return Err(error)}copy};changed(&app);
 let background_app=app.clone();let feedback=settings.clone();let upload_id=id.clone();let result=tauri::async_runtime::spawn_blocking(move||{wait_turn(&background_app,&upload_id)?;execute(background_app,settings,upload_id,job.naming,job.size)}).await.map_err(|e|format!("Could not retry upload: {e}"))?;
 if !matches!(&result,Err(error) if error==crate::sftp::UPLOAD_CANCELLED){crate::notifications::notify(app.clone(),&feedback,result.is_ok(),Some(job.size),None);}let link=result?;crate::copy_text(link.clone()).map_err(|e|format!("Upload succeeded, but the link could not be copied: {link} ({e})"))?;Ok(link)
}

#[cfg(test)] mod tests {
 use super::*;
 #[test] fn priority_uploads_use_at_most_two_connections(){
  let settings=SftpSettings::default();let make=|id:&str,status:&str,size:u64|Job{id:id.into(),name:"x.png".into(),size,naming:UploadName::Random("png".into()),destination:Destination::from_settings(&settings),status:status.into(),error:String::new(),percent:0,attempt:0,max_retries:0};
  let mut jobs=vec![make("large","uploading",PRIORITY_LIMIT),make("waiting-large","queued",PRIORITY_LIMIT+1),make("small","queued",PRIORITY_LIMIT-1),make("small2","queued",1)];
  assert!(!is_turn(&jobs,"waiting-large"));assert!(is_turn(&jobs,"small"));assert!(!is_turn(&jobs,"small2"));jobs[2].status="uploading".into();assert!(!is_turn(&jobs,"small2"));assert!(!is_turn(&jobs,"waiting-large"));jobs[2].status="failed".into();assert!(is_turn(&jobs,"small2"));jobs[3].status="uploading".into();jobs[0].status="failed".into();assert!(!is_turn(&jobs,"waiting-large"));jobs[3].status="failed".into();assert!(is_turn(&jobs,"waiting-large"));
 }
 #[test] fn priority_upload_bypasses_preparing_large_but_keeps_small_order(){
  let settings=SftpSettings::default();let make=|id:&str,status:&str,size:u64|Job{id:id.into(),name:"x".into(),size,naming:UploadName::Random("png".into()),destination:Destination::from_settings(&settings),status:status.into(),error:String::new(),percent:0,attempt:0,max_retries:0};
  let mut jobs=vec![make("preparing","preparing",PRIORITY_LIMIT),make("first-small","queued",1),make("second-small","queued",2)];assert!(is_turn(&jobs,"first-small"));assert!(!is_turn(&jobs,"second-small"));jobs[1].status="uploading".into();assert!(is_turn(&jobs,"second-small"));
 }
 #[test] fn priority_can_open_a_second_connection_while_first_is_live(){
  use std::{io::Cursor,sync::mpsc,time::{Duration,Instant}};
  let listener=std::net::TcpListener::bind(("127.0.0.1",0)).unwrap();listener.set_nonblocking(true).unwrap();let port=listener.local_addr().unwrap().port();let (events_tx,events_rx)=mpsc::channel();
  let server=std::thread::spawn(move||{let deadline=Instant::now()+Duration::from_secs(8);let mut open=Vec::new();while Instant::now()<deadline&&open.len()<2{match listener.accept(){Ok((socket,_))=>{open.push(socket);events_tx.send(open.len()).unwrap()},Err(error) if error.kind()==std::io::ErrorKind::WouldBlock=>std::thread::sleep(Duration::from_millis(10)),Err(error)=>panic!("{error}")}}open.len()});
  let settings=SftpSettings{host:"127.0.0.1".into(),port,username:"test".into(),password:"test".into(),directory:"/test".into(),url:"https://example.invalid/".into(),..Default::default()};
  let first_settings=settings.clone();let first=std::thread::spawn(move||crate::sftp::run_upload(first_settings,Cursor::new(vec![0]),UploadName::Random("png".into()),false,None,None));assert_eq!(events_rx.recv_timeout(Duration::from_secs(5)).unwrap(),1);
  let make=|id:&str,status:&str,size:u64|Job{id:id.into(),name:"x".into(),size,naming:UploadName::Random("png".into()),destination:Destination::from_settings(&settings),status:status.into(),error:String::new(),percent:0,attempt:0,max_retries:0};let jobs=vec![make("large","uploading",PRIORITY_LIMIT),make("small","queued",PRIORITY_LIMIT-1)];assert!(is_turn(&jobs,"small"));
  let second=std::thread::spawn(move||crate::sftp::run_upload(settings,Cursor::new(vec![0]),UploadName::Random("png".into()),false,None,None));assert_eq!(events_rx.recv_timeout(Duration::from_secs(5)).unwrap(),2);assert_eq!(server.join().unwrap(),2);assert!(first.join().unwrap().is_err());assert!(second.join().unwrap().is_err());
 }
 #[test] fn restart_distinguishes_waiting_from_incomplete_snapshots(){
  let settings=SftpSettings::default();let make=|id:&str,status:&str|Job{id:id.into(),name:"file".into(),size:1,naming:UploadName::Random("png".into()),destination:Destination::from_settings(&settings),status:status.into(),error:String::new(),percent:25,attempt:0,max_retries:0};let mut jobs=vec![make("a","queued"),make("b","preparing")];assert!(recover_interrupted(&mut jobs));assert_eq!(jobs[0].status,"failed");assert!(jobs[0].error.contains("Retry"));assert_eq!(jobs[1].status,"incomplete");assert!(jobs[1].error.contains("add the original"));
 }
 #[test] fn interrupted_uploads_become_retryable_and_keep_destination(){
  let settings=SftpSettings{host:"host.example".into(),port:22,username:"u".into(),directory:"/images".into(),url:"https://host.example/".into(),password:"secret".into(),..Default::default()};
  let job=Job{id:"abc123".into(),name:"image.png".into(),size:42,naming:UploadName::Random("png".into()),destination:Destination::from_settings(&settings),status:"uploading".into(),error:String::new(),percent:70,attempt:1,max_retries:2};
  let encoded=serde_json::to_string(&vec![job]).unwrap();assert!(!encoded.contains("secret"));let mut restored:Vec<Job>=serde_json::from_str(&encoded).unwrap();assert!(recover_interrupted(&mut restored));assert_eq!(restored[0].status,"failed");assert_eq!(restored[0].percent,0);assert!(restored[0].error.contains("may already have completed"));assert_eq!(restored[0].destination,Destination::from_settings(&settings));let mut changed=settings.clone();changed.url="https://other.example/".into();assert!(restored[0].destination.accepts(&Destination::from_settings(&changed)));changed.host="other.example".into();assert!(!restored[0].destination.accepts(&Destination::from_settings(&changed)));assert!(!recover_interrupted(&mut restored));
 }
}
