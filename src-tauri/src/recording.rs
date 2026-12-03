use std::{path::PathBuf, sync::Mutex, time::{SystemTime,UNIX_EPOCH}, os::windows::ffi::OsStrExt};
use tauri::{Emitter,Manager,PhysicalPosition,PhysicalSize,State,WebviewUrl,WebviewWindow,WebviewWindowBuilder};

#[derive(Default)]
pub struct RecordingState { active:Mutex<Option<RecordingSession>>, pending:Mutex<Option<PendingRecording>> }
#[derive(Clone,Copy)]
struct PendingRecording { monitor:crate::DisplayBounds, x:i32, y:i32, width:i32, height:i32 }
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) enum StopIntent { Save, Discard }
struct RecordingSession { path:PathBuf, started:std::time::Instant, stopping:bool, intent:Option<StopIntent> }
impl RecordingState {
 fn begin_stop(&self,intent:StopIntent)->Result<(PathBuf,StopIntent),String>{
  let mut active=self.active.lock().map_err(|_|"Recording state unavailable")?;
  let session=active.as_mut().ok_or("No recording is in progress.")?;
  if session.stopping{return Err("Recording is already being finalized.".into())}
  session.stopping=true;let intent=*session.intent.get_or_insert(intent);Ok((session.path.clone(),intent))
 }
 fn end_stop(&self,retry:bool){if let Ok(mut active)=self.active.lock(){if retry {if let Some(session)=active.as_mut(){session.stopping=false;}}else{*active=None;}}}
}

#[tauri::command] pub fn recording_elapsed(state:State<'_,RecordingState>)->Result<u64,String>{let active=state.active.lock().map_err(|_|"Recording state unavailable")?;let session=active.as_ref().filter(|s|!s.stopping&&s.intent.is_none()).ok_or("No recording is in progress")?;Ok(session.started.elapsed().as_millis().min(u64::MAX as u128) as u64)}

extern "C" {
 fn serashot_record_start(path:*const u16,x:i32,y:i32,width:i32,height:i32,monitor_left:i32,monitor_top:i32,fps:u32,quality:u32,include_audio:i32)->i32;
 fn serashot_record_stop(error:*mut u16,error_capacity:i32)->i32;
 fn serashot_outline_start(x:i32,y:i32,width:i32,height:i32)->i32;
 fn serashot_outline_stop();
 #[cfg(test)] fn serashot_outline_visible()->i32;
}
pub fn close_outline(){unsafe{serashot_outline_stop();}}
fn desktop_region(monitor:crate::DisplayBounds,x:i32,y:i32,width:i32,height:i32)->Result<(i32,i32),String>{if x<0||y<0||width<2||height<2||x.checked_add(width).is_none_or(|end|end>monitor.width)||y.checked_add(height).is_none_or(|end|end>monitor.height){return Err("Select an area at least 2 pixels wide and high within the display.".into())}Ok((monitor.left.checked_add(x).ok_or("Invalid display coordinates")?,monitor.top.checked_add(y).ok_or("Invalid display coordinates")?))}

#[tauri::command]
pub async fn prepare_recording_controls(window:WebviewWindow,app:tauri::AppHandle,state:State<'_,RecordingState>,selection:State<'_,crate::selection::SelectionState>,x:i32,y:i32,width:i32,height:i32,toolbar_x:i32,toolbar_y:i32)->Result<(),String> {
 if window.label()!="selection"{return Err("Invalid selection window".into())}
 let monitor=selection.monitor()?;let (screen_x,screen_y)=desktop_region(monitor,x,y,width,height)?;
 if toolbar_x<0||toolbar_y<0||toolbar_x>=monitor.width||toolbar_y>=monitor.height{return Err("Invalid recording controls position".into())}
 let controls_x=monitor.left.checked_add(toolbar_x).ok_or("Invalid recording controls position")?;let controls_y=monitor.top.checked_add(toolbar_y).ok_or("Invalid recording controls position")?;
 let scale=window.scale_factor().map_err(|e|format!("Could not determine display scale: {e}"))?;let controls_size=PhysicalSize::new((304.0*scale).round() as u32,(52.0*scale).round() as u32);
 if state.active.lock().map_err(|_|"Recording state unavailable")?.is_some(){return Err("A recording is already in progress.".into())}
 {let mut pending=state.pending.lock().map_err(|_|"Recording state unavailable")?;if pending.is_some(){return Err("A recording selection is already open.".into())}*pending=Some(PendingRecording{monitor,x,y,width,height});}
 let result=(||->Result<(),String>{
  window.hide().map_err(|e|format!("Could not hide selection: {e}"))?;
  let outline=unsafe{serashot_outline_start(screen_x,screen_y,width,height)};
  if outline!=0{return Err(format!("Could not create an outline excluded from capture (error {outline})."))}
  let controls=WebviewWindowBuilder::new(&app,"recording-controls",WebviewUrl::App("recording-controls.html".into())).title("Serashot recording").theme(Some(tauri::Theme::Dark)).inner_size(304.0,52.0).decorations(false).resizable(false).always_on_top(true).skip_taskbar(true).focused(false).visible(false).build().map_err(|e|format!("Could not open recording controls: {e}"))?;
  if let Err(error)=controls.set_position(PhysicalPosition::new(controls_x,controls_y)).and_then(|_|controls.set_size(controls_size)).and_then(|_|controls.show()){let _=controls.close();return Err(format!("Could not open recording controls: {error}"))}Ok(())
 })();
 if result.is_err(){close_outline();if let Ok(mut pending)=state.pending.lock(){*pending=None;}}result
}

#[tauri::command]
pub async fn start_region_recording(window:WebviewWindow,app:tauri::AppHandle,state:State<'_,RecordingState>)->Result<(),String> {
 if window.label()!="recording-controls"{return Err("Invalid recording controls window".into())}
 let mut active=state.active.lock().map_err(|_|"Recording state unavailable")?;if active.is_some(){return Err("A recording is already in progress.".into())}
 let mut pending=state.pending.lock().map_err(|_|"Recording state unavailable")?;let region=pending.as_ref().copied().ok_or("No recording region selected.")?;
 let settings=crate::sftp::load_settings()?;if ![15,30,60].contains(&settings.recording_fps)||!(1..=100).contains(&settings.recording_quality){return Err("Invalid recording settings.".into())}
 let stamp=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?.as_nanos();let path=std::env::temp_dir().join(format!("serashot-{}-{stamp}.mp4",std::process::id()));
 let wide:Vec<u16>=path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
 let result=unsafe{serashot_record_start(wide.as_ptr(),region.x,region.y,region.width,region.height,region.monitor.left,region.monitor.top,settings.recording_fps,settings.recording_quality,settings.recording_audio as i32)};
 if result!=0{return Err(format!("Could not start recording (error {result:#x})."))}
 *pending=None;*active=Some(RecordingSession{path,started:std::time::Instant::now(),stopping:false,intent:None});crate::tray::set_recording_active(&app,true);let _=app.emit("recording-status","recording");Ok(())
}

#[tauri::command]
pub async fn cancel_recording_selection(window:WebviewWindow,state:State<'_,RecordingState>)->Result<(),String>{
 if window.label()!="recording-controls"{return Err("Invalid recording controls window".into())}
 let mut pending=state.pending.lock().map_err(|_|"Recording state unavailable")?;
 if pending.take().is_none(){return Err("No recording selection is pending.".into())}drop(pending);close_outline();window.close().map_err(|e|e.to_string())
}

fn save_recording(path:&std::path::Path)->Result<Option<PathBuf>,String> {unsafe {
 let mut file=vec![0u16;32768];let name:Vec<u16>="Recording.mp4\0".encode_utf16().collect();file[..name.len()].copy_from_slice(&name);
 let filter:Vec<u16>="MP4 video\0*.mp4\0\0".encode_utf16().collect();let ext:Vec<u16>="mp4\0".encode_utf16().collect();
 let mut ofn:crate::OpenFileName=std::mem::zeroed();ofn.size=std::mem::size_of::<crate::OpenFileName>() as u32;ofn.filter=filter.as_ptr();ofn.filter_index=1;ofn.file=file.as_mut_ptr();ofn.max_file=file.len() as u32;ofn.default_ext=ext.as_ptr();ofn.flags=0x00000002|0x00000800|0x00080000;
 if crate::GetSaveFileNameW(&mut ofn)==0 {let err=crate::CommDlgExtendedError();return if err==0 {Ok(None)}else{Err(format!("Save dialog failed: {err}"))}}
 let end=file.iter().position(|&c|c==0).unwrap_or(file.len());let destination=PathBuf::from(std::ffi::OsString::from_wide(&file[..end]));std::fs::copy(path,&destination).map_err(|e|format!("Could not save recording: {e}"))?;Ok(Some(destination))
}}
use std::os::windows::ffi::OsStringExt;

// A timed-out stop keeps the native recorder and its temporary path alive so the
// user can wait again. Never start another capture while it is still finishing.
async fn stop_native(app:&tauri::AppHandle,intent:StopIntent)->Result<(PathBuf,StopIntent),String> {
 let (path,intent)=app.state::<RecordingState>().begin_stop(intent)?;
 crate::tray::set_recording_active(app,false);
 close_outline();
 if let Some(window)=app.get_webview_window("recording-controls") {let _=window.hide();}
 let _=app.emit("recording-status","processing");
 let stopped=tauri::async_runtime::spawn_blocking(|| {
  let mut error=vec![0u16;2048];let code=unsafe{serashot_record_stop(error.as_mut_ptr(),error.len() as i32)};
  let n=error.iter().position(|&c|c==0).unwrap_or(error.len());(code,String::from_utf16_lossy(&error[..n]))
 }).await;
 match stopped {
  Ok((0,_))=>Ok((path,intent)),
  Ok((code,detail))=>{
   let retry=code == -2;app.state::<RecordingState>().end_stop(retry);
   crate::tray::set_recording_active(app,retry);
   let _=app.emit("recording-status",if retry {"retry"} else {"idle"});
   if let Some(controls)=app.get_webview_window("recording-controls"){let _=controls.close();}
   Err(format!("Recording failed: {detail} (error {code}). Temporary recording file: {}",path.display()))
  }
  Err(error)=>{
   // A panic leaves native recorder ownership uncertain. Keep the session and
   // block a new start rather than risk calling the native recorder concurrently.
   app.state::<RecordingState>().end_stop(true);crate::tray::set_recording_active(app,true);let _=app.emit("recording-status","retry");
   if let Some(controls)=app.get_webview_window("recording-controls"){let _=controls.close();}
   Err(format!("Could not stop recording: {error}. Temporary recording file: {}",path.display()))
  }
 }
}

pub(crate) async fn process_recorded_file(app:tauri::AppHandle,path:PathBuf,intent:StopIntent)->Result<String,String> {
 let saved_path=path.clone();let upload_app=app.clone();
 let result=tauri::async_runtime::spawn_blocking(move || {
  if intent==StopIntent::Discard {
   std::fs::remove_file(&saved_path).map_err(|e|format!("Could not remove cancelled recording {}: {e}",saved_path.display()))?;
   return Ok("Recording discarded.".to_string());
  }
  let settings=crate::sftp::load_settings().map_err(|e|format!("{e} Recording kept at {}",saved_path.display()))?;
  let local_path=if settings.local_save {let input=std::fs::File::open(&saved_path).map_err(|e|format!("{e} Recording kept at {}",saved_path.display()))?;Some(crate::local::save_copy(&settings,"mp4",input).map_err(|e|format!("{e} Recording kept at {}",saved_path.display()))?)} else {None};
  if settings.enabled {
   let file=std::fs::File::open(&saved_path).map_err(|e|e.to_string())?;let len=file.metadata().map_err(|e|e.to_string())?.len();
   let link=crate::sftp::upload_data_with_progress(settings.clone(),file,crate::sftp::UploadName::Random("mp4".into()),false,Some((upload_app.clone(),len)));
   if !matches!(&link,Err(error) if error==crate::sftp::UPLOAD_CANCELLED){crate::notifications::notify(upload_app,&settings,link.is_ok(),Some(len),None);}let link=match link{Ok(link)=>link,Err(e)=>{let keep=local_path.as_ref().unwrap_or(&saved_path);if local_path.is_some(){let _=std::fs::remove_file(&saved_path);}return Err(format!("{e} Recording saved at {}",keep.display()))}};
   if let Err(e)=crate::copy_text(link.clone()){let keep=local_path.as_ref().unwrap_or(&saved_path);if local_path.is_some(){let _=std::fs::remove_file(&saved_path);}return Err(format!("Upload succeeded, but the link could not be copied: {link} ({e}). Recording kept at {}",keep.display()))}let _=std::fs::remove_file(&saved_path);Ok(format!("Uploaded and copied: {link}"))
  } else if let Some(destination)=local_path {let _=std::fs::remove_file(&saved_path);Ok(format!("Recording saved: {}",destination.display()))} else {match save_recording(&saved_path) {Ok(Some(destination))=>{let _=std::fs::remove_file(&saved_path);Ok(format!("Recording saved: {}",destination.display()))},Ok(None)=>Err(format!("Save cancelled. Recording kept at {}",saved_path.display())),Err(error)=>Err(format!("{error} Recording kept at {}",saved_path.display()))}}
 }).await.unwrap_or_else(|e|Err(format!("Could not finish recording: {e}. Temporary recording file: {}",path.display())));
 result
}

async fn finish_recording(app:tauri::AppHandle,intent:StopIntent)->Result<String,String> {
 let (path,intent)=stop_native(&app,intent).await?;
 if intent==StopIntent::Save {
  match crate::sftp::load_settings() {
   Ok(settings) if settings.video_editor_enabled => {
    let opened=crate::video_editor::open_video_editor(&app,path.clone());
    app.state::<RecordingState>().end_stop(false);let _=app.emit("recording-status","idle");if let Some(controls)=app.get_webview_window("recording-controls"){let _=controls.close();}
    return opened.map(|_|"Recording opened in video editor.".to_string()).map_err(|error|format!("{error} Recording kept at {}",path.display()));
   }
   Err(error)=>{app.state::<RecordingState>().end_stop(false);let _=app.emit("recording-status","idle");return Err(format!("{error} Recording kept at {}",path.display()));}
   _=>{}
  }
 }
 let result=process_recorded_file(app.clone(),path,intent).await;
 app.state::<RecordingState>().end_stop(false);
 let _=app.emit("recording-status","idle");if let Some(controls)=app.get_webview_window("recording-controls"){let _=controls.close();}result
}

pub async fn stop(app:tauri::AppHandle)->Result<String,String> {finish_recording(app,StopIntent::Save).await}

#[tauri::command] pub async fn stop_region_recording(window:WebviewWindow,app:tauri::AppHandle)->Result<String,String>{let result=stop(app.clone()).await;if window.label()=="recording-controls" {if let Err(error)=&result {crate::selection::show_capture_error(error.clone()).await;}}if let Some(controls)=app.get_webview_window("recording-controls"){let _=controls.close();}result}

#[tauri::command] pub async fn cancel_region_recording(app:tauri::AppHandle)->Result<(),String>{
 let result=finish_recording(app.clone(),StopIntent::Discard).await.map(|_|());
 if let Err(error)=&result {crate::selection::show_capture_error(error.clone()).await;}
 if let Some(controls)=app.get_webview_window("recording-controls"){let _=controls.close();}
 result
}

#[cfg(test)] mod tests {
 #[test] #[ignore = "requires ffmpeg and Windows media API access"] fn native_trim_test() {
  use std::os::windows::ffi::OsStrExt;
  extern "C" { fn serashot_video_frame_rate(input:*const u16,numerator:*mut u32,denominator:*mut u32)->i32; fn serashot_trim_video(input:*const u16,output:*const u16,start:i64,end:i64,error:*mut u16,error_capacity:i32)->i32; }
  let input=std::env::temp_dir().join(format!("serashot-trim-test-{}.mp4",std::process::id()));
  let output=std::env::temp_dir().join(format!("serashot-trim-output-{}.mp4",std::process::id()));
  let generated=std::process::Command::new("ffmpeg").args(["-v","error","-f","lavfi","-i","testsrc2=size=320x240:rate=30","-f","lavfi","-i","sine=frequency=440:sample_rate=48000","-t","4","-c:v","libx264","-pix_fmt","yuv420p","-c:a","aac","-y"]).arg(&input).status().expect("ffmpeg is required");assert!(generated.success());std::fs::write(&output,[]).unwrap();
  let wide=|p:&std::path::Path|p.as_os_str().encode_wide().chain(std::iter::once(0)).collect::<Vec<_>>();
  let (mut numerator,mut denominator)=(0u32,0u32);let rate_result=unsafe{serashot_video_frame_rate(wide(&input).as_ptr(),&mut numerator,&mut denominator)};assert_eq!(rate_result,0);assert_eq!((numerator,denominator),(30,1));
  let mut error=vec![0u16;2048];let result=unsafe{serashot_trim_video(wide(&input).as_ptr(),wide(&output).as_ptr(),10_000_000,10_000_000,error.as_mut_ptr(),error.len() as i32)};
  let probe=std::process::Command::new("ffprobe").args(["-v","error","-show_entries","format=duration:stream=codec_type,width,height","-of","json"]).arg(&output).output().expect("ffprobe is required");let _=std::fs::remove_file(input);let _=std::fs::remove_file(output);
  assert_eq!(result,0,"{}",String::from_utf16_lossy(&error[..error.iter().position(|&c|c==0).unwrap_or(error.len())]));assert!(probe.status.success());
  let metadata:serde_json::Value=serde_json::from_slice(&probe.stdout).unwrap();let duration=metadata["format"]["duration"].as_str().unwrap().parse::<f64>().unwrap();assert!((1.9..2.2).contains(&duration));let streams=metadata["streams"].as_array().unwrap();assert!(streams.iter().any(|s|s["codec_type"]=="audio"));assert!(streams.iter().any(|s|s["codec_type"]=="video"&&s["width"]==320&&s["height"]==240));
 }

 use super::*;
 #[test] fn stopping_serializes_calls_and_keeps_timed_out_recording_for_retry(){
  let state=RecordingState::default();
  assert!(state.begin_stop(StopIntent::Save).is_err());
  let path=PathBuf::from("recording.mp4");
  *state.active.lock().unwrap()=Some(RecordingSession{path:path.clone(),started:std::time::Instant::now(),stopping:false,intent:None});
  assert_eq!(state.begin_stop(StopIntent::Discard).unwrap(),(path.clone(),StopIntent::Discard));
  assert!(state.begin_stop(StopIntent::Save).unwrap_err().contains("already being finalized"));
  state.end_stop(true);
  assert_eq!(state.active.lock().unwrap().as_ref().unwrap().intent,Some(StopIntent::Discard));
  assert_eq!(state.begin_stop(StopIntent::Save).unwrap(),(path,StopIntent::Discard));
  state.end_stop(false);
  assert!(state.active.lock().unwrap().is_none());
 }
 #[test] fn desktop_region_converts_and_validates_monitor_coordinates(){
  let left=crate::DisplayBounds{left:-1920,top:-200,width:1920,height:1080};
  assert_eq!(desktop_region(left,100,50,320,240).unwrap(),(-1820,-150));
  assert_eq!(desktop_region(left,1918,1078,2,2).unwrap(),(-2,878));
  assert!(desktop_region(left,-1,0,10,10).is_err());assert!(desktop_region(left,1919,0,2,2).is_err());assert!(desktop_region(left,0,0,i32::MAX,2).is_err());
  let right=crate::DisplayBounds{left:1920,top:0,width:2560,height:1440};assert_eq!(desktop_region(right,20,30,100,80).unwrap(),(1940,30));
 }
 #[test] #[ignore] fn native_recording_without_audio_finishes() {
  let path=std::env::temp_dir().join(format!("serashot-no-audio-test-{}.mp4",std::process::id()));
  let monitor=crate::monitor_for_cursor().expect("Could not find monitor under cursor");
  let wide:Vec<u16>=path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
  assert_eq!(unsafe{serashot_record_start(wide.as_ptr(),20,20,320,240,monitor.left,monitor.top,30,70,0)},0);
  std::thread::sleep(std::time::Duration::from_secs(3));
  let mut error=vec![0u16;2048];let stopped=unsafe{serashot_record_stop(error.as_mut_ptr(),error.len() as i32)};
  assert_eq!(stopped,0,"{}",String::from_utf16_lossy(&error));
  let output=std::process::Command::new("ffprobe").args(["-v","error","-show_entries","stream=codec_type,width,height","-of","json"]).arg(&path).output().expect("ffprobe is required to verify the recording");
  let _=std::fs::remove_file(&path);
  assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
  let json:serde_json::Value=serde_json::from_slice(&output.stdout).unwrap();let streams=json["streams"].as_array().unwrap();
  assert!(streams.iter().any(|s|s["codec_type"]=="video"&&s["width"]==320&&s["height"]==240));
  assert!(!streams.iter().any(|s|s["codec_type"]=="audio"));
 }
 #[test] #[ignore] fn native_recording_contains_selected_region_and_audio() {
  let path=std::env::temp_dir().join(format!("serashot-recording-test-{}.mp4",std::process::id()));
  let monitor=crate::monitor_for_cursor().expect("Could not find monitor under cursor");let screenshot=crate::capture_bitmap_on(monitor).expect("Could not capture desktop for region comparison");
  let screen_width=i32::from_le_bytes(screenshot[18..22].try_into().unwrap()) as usize;
  struct OutlineGuard;impl Drop for OutlineGuard{fn drop(&mut self){close_outline();}}
  assert_eq!(unsafe{serashot_outline_start(monitor.left+20,monitor.top+20,320,240)},0,"Could not start recording outline");let _guard=OutlineGuard;
  assert_ne!(unsafe{serashot_outline_visible()},0,"Recording outline is not visible");
  let wide:Vec<u16>=path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
  assert_eq!(unsafe{serashot_record_start(wide.as_ptr(),20,20,320,240,monitor.left,monitor.top,30,70,1)},0);
  std::thread::sleep(std::time::Duration::from_secs(2));
  #[link(name="user32")] extern "system" {fn MessageBeep(kind:u32)->i32;}
  unsafe{MessageBeep(0x40);}
  std::thread::sleep(std::time::Duration::from_secs(3));
  let mut error=vec![0u16;2048];let stopped=unsafe{serashot_record_stop(error.as_mut_ptr(),error.len() as i32)};
  assert_eq!(stopped,0,"{}",String::from_utf16_lossy(&error));
  let output=std::process::Command::new("ffprobe").args(["-v","error","-show_entries","stream=codec_type,width,height","-of","json"]).arg(&path).output().expect("ffprobe is required to verify the recording");
  let volume=std::process::Command::new("ffmpeg").args(["-hide_banner","-i"]).arg(&path).args(["-vn","-af","volumedetect","-f","null","-"]).output().expect("ffmpeg is required to inspect recording audio");
  let frame=std::process::Command::new("ffmpeg").args(["-v","error","-i"]).arg(&path).args(["-frames:v","1","-f","rawvideo","-pix_fmt","rgb24","-"]).output().expect("ffmpeg is required to inspect recording video");
  let _=std::fs::remove_file(&path);
  assert!(output.status.success(),"{}",String::from_utf8_lossy(&output.stderr));
  let json:serde_json::Value=serde_json::from_slice(&output.stdout).unwrap();let streams=json["streams"].as_array().unwrap();
  assert!(streams.iter().any(|s|s["codec_type"]=="video"&&s["width"]==320&&s["height"]==240));
  assert!(streams.iter().any(|s|s["codec_type"]=="audio"));
  let volume_log=String::from_utf8_lossy(&volume.stderr);let peak=volume_log.lines().find_map(|line|line.split_once("max_volume:").and_then(|(_,v)|v.trim().split_whitespace().next()?.parse::<f32>().ok()));assert!(volume.status.success()&&peak.is_some_and(|v|v > -70.0),"Audio contains no detectable sound: {volume_log}");
  assert!(frame.status.success()&&frame.stdout.len()==320*240*3&&frame.stdout.iter().any(|&v|v>10),"Video frame is empty or black");
  let mut new_outline_pixels=0;let mut border_pixels=0;
  for y in 0..240{for x in 0..320{if x>=4&&x<316&&y>=4&&y<236{continue}let source=54+((y+20)*screen_width+x+20)*4;let video=(y*320+x)*3;let green=|r:u8,g:u8,b:u8|r>165&&g>205&&b>55&&b<130;let was_green=green(screenshot[source+2],screenshot[source+1],screenshot[source]);let now_green=green(frame.stdout[video],frame.stdout[video+1],frame.stdout[video+2]);if now_green&&!was_green{new_outline_pixels+=1}border_pixels+=1;}}
  assert!(new_outline_pixels*10<border_pixels,"The recording appears to contain the outline ({new_outline_pixels}/{border_pixels} border pixels)");
  let mut difference=0u64;let mut samples=0u64;
  for y in (0..240).step_by(8){for x in (0..320).step_by(8){let source=54+((y+20)*screen_width+x+20)*4;let video=(y*320+x)*3;for c in 0..3 {difference+=(screenshot[source+2-c] as i32-frame.stdout[video+c] as i32).unsigned_abs() as u64;samples+=1;}}}
  assert!(difference/samples<60,"Recorded frame does not match the selected desktop region (mean difference {})",difference/samples);
  drop(_guard);assert_eq!(unsafe{serashot_outline_visible()},0,"Recording outline remained visible after stopping");
 }
}
