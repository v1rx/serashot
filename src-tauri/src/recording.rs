use std::{path::PathBuf, sync::Mutex, time::{SystemTime,UNIX_EPOCH}, os::windows::ffi::OsStrExt};
use tauri::{Emitter,Manager,PhysicalPosition,PhysicalSize,State,WebviewUrl,WebviewWindow,WebviewWindowBuilder};

#[derive(Default)]
pub struct RecordingState { active:Mutex<Option<PathBuf>>, started:Mutex<Option<std::time::Instant>> }

#[tauri::command] pub fn recording_elapsed(state:State<'_,RecordingState>)->Result<u64,String>{let started=state.started.lock().map_err(|_|"Recording state unavailable")?;started.map(|time|time.elapsed().as_millis().min(u64::MAX as u128) as u64).ok_or("No recording is in progress".into())}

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
pub async fn start_region_recording(window:WebviewWindow,app:tauri::AppHandle,state:State<'_,RecordingState>,selection:State<'_,crate::selection::SelectionState>,x:i32,y:i32,width:i32,height:i32,toolbar_x:i32,toolbar_y:i32)->Result<(),String> {
 if window.label()!="selection"{return Err("Invalid selection window".into())}let monitor=selection.monitor()?;let (screen_x,screen_y)=desktop_region(monitor,x,y,width,height)?;if toolbar_x<0||toolbar_y<0||toolbar_x>=monitor.width||toolbar_y>=monitor.height{return Err("Invalid recording controls position".into())}let controls_x=monitor.left.checked_add(toolbar_x).ok_or("Invalid recording controls position")?;let controls_y=monitor.top.checked_add(toolbar_y).ok_or("Invalid recording controls position")?;let scale=window.scale_factor().map_err(|e|format!("Could not determine display scale: {e}"))?;let controls_size=PhysicalSize::new((304.0*scale).round() as u32,(52.0*scale).round() as u32);
 let mut active=state.active.lock().map_err(|_|"Recording state unavailable")?;
 if active.is_some(){return Err("A recording is already in progress.".into())}
 let settings=crate::sftp::load_settings()?;if ![15,30,60].contains(&settings.recording_fps)||!(1..=100).contains(&settings.recording_quality){return Err("Invalid recording settings.".into())}
 let stamp=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|e|e.to_string())?.as_nanos();
 let path=std::env::temp_dir().join(format!("serashot-{}-{stamp}.mp4",std::process::id()));
 let wide:Vec<u16>=path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
 let outline=unsafe{serashot_outline_start(screen_x,screen_y,width,height)};
 if outline!=0{return Err(format!("Could not create an outline excluded from capture (error {outline})."))}
 let result=unsafe{serashot_record_start(wide.as_ptr(),x,y,width,height,monitor.left,monitor.top,settings.recording_fps,settings.recording_quality,settings.recording_audio as i32)};
 if result!=0{close_outline();return Err(format!("Could not start recording (error {result:#x})."))}
 *state.started.lock().map_err(|_|"Recording state unavailable")?=Some(std::time::Instant::now());
 let controls=WebviewWindowBuilder::new(&app,"recording-controls",WebviewUrl::App("recording-controls.html".into())).title("Serashot recording").theme(Some(tauri::Theme::Dark)).inner_size(304.0,52.0).decorations(false).resizable(false).always_on_top(true).skip_taskbar(true).focused(false).visible(false).build().and_then(|controls|{if let Err(error)=controls.set_position(PhysicalPosition::new(controls_x,controls_y)).and_then(|_|controls.set_size(controls_size)).and_then(|_|controls.show()){let _=controls.close();Err(error)}else{Ok(controls)}});
 if let Err(error)=controls {close_outline();if let Ok(mut started)=state.started.lock(){*started=None;}let mut buffer=vec![0u16;2048];unsafe{serashot_record_stop(buffer.as_mut_ptr(),buffer.len() as i32)};let _=std::fs::remove_file(&path);return Err(format!("Could not open recording controls: {error}"))}
 *active=Some(path);let _=app.emit("recording-status","recording");Ok(())
}

fn save_recording(path:&std::path::Path)->Result<Option<PathBuf>,String> {unsafe {
 let mut file=vec![0u16;32768];let name:Vec<u16>="Recording.mp4\0".encode_utf16().collect();file[..name.len()].copy_from_slice(&name);
 let filter:Vec<u16>="MP4 video\0*.mp4\0\0".encode_utf16().collect();let ext:Vec<u16>="mp4\0".encode_utf16().collect();
 let mut ofn:crate::OpenFileName=std::mem::zeroed();ofn.size=std::mem::size_of::<crate::OpenFileName>() as u32;ofn.filter=filter.as_ptr();ofn.filter_index=1;ofn.file=file.as_mut_ptr();ofn.max_file=file.len() as u32;ofn.default_ext=ext.as_ptr();ofn.flags=0x00000002|0x00000800|0x00080000;
 if crate::GetSaveFileNameW(&mut ofn)==0 {let err=crate::CommDlgExtendedError();return if err==0 {Ok(None)}else{Err(format!("Save dialog failed: {err}"))}}
 let end=file.iter().position(|&c|c==0).unwrap_or(file.len());let destination=PathBuf::from(std::ffi::OsString::from_wide(&file[..end]));std::fs::copy(path,&destination).map_err(|e|format!("Could not save recording: {e}"))?;Ok(Some(destination))
}}
use std::os::windows::ffi::OsStringExt;

pub async fn stop(app:tauri::AppHandle)->Result<String,String> {
 let path={let state=app.state::<RecordingState>();let mut active=state.active.lock().map_err(|_|"Recording state unavailable")?;active.take().ok_or("No recording is in progress.")?};
 close_outline();
 if let Ok(mut started)=app.state::<RecordingState>().started.lock(){*started=None;}
 if let Some(window)=app.get_webview_window("recording-controls") {let _=window.hide();}
 let _=app.emit("recording-status","processing");
 let saved_path=path.clone();let upload_app=app.clone();
 let result=tauri::async_runtime::spawn_blocking(move || {
  let mut error=vec![0u16;2048];let code=unsafe{serashot_record_stop(error.as_mut_ptr(),error.len() as i32)};
  if code!=0 {let n=error.iter().position(|&c|c==0).unwrap_or(error.len());let detail=String::from_utf16_lossy(&error[..n]);return Err(format!("Recording failed: {detail} (error {code}). Recording file: {}",saved_path.display()))}
  let settings=crate::sftp::load_settings().map_err(|e|format!("{e} Recording kept at {}",saved_path.display()))?;
  let local_path=if settings.local_save {let input=std::fs::File::open(&saved_path).map_err(|e|format!("{e} Recording kept at {}",saved_path.display()))?;Some(crate::local::save_copy(&settings,"mp4",input).map_err(|e|format!("{e} Recording kept at {}",saved_path.display()))?)} else {None};
  if settings.enabled {
   let file=std::fs::File::open(&saved_path).map_err(|e|e.to_string())?;let len=file.metadata().map_err(|e|e.to_string())?.len();
   let link=crate::sftp::upload_data_with_progress(settings.clone(),file,crate::sftp::UploadName::Random("mp4"),false,Some((upload_app.clone(),len)));
   if !matches!(&link,Err(error) if error==crate::sftp::UPLOAD_CANCELLED){crate::notifications::notify(upload_app,&settings,link.is_ok(),Some(len),None);}let link=match link{Ok(link)=>link,Err(e)=>{let keep=local_path.as_ref().unwrap_or(&saved_path);if local_path.is_some(){let _=std::fs::remove_file(&saved_path);}return Err(format!("{e} Recording saved at {}",keep.display()))}};
   if let Err(e)=crate::copy_text(link.clone()){let keep=local_path.as_ref().unwrap_or(&saved_path);if local_path.is_some(){let _=std::fs::remove_file(&saved_path);}return Err(format!("Upload succeeded, but the link could not be copied: {link} ({e}). Recording kept at {}",keep.display()))}let _=std::fs::remove_file(&saved_path);Ok(format!("Uploaded and copied: {link}"))
  } else if let Some(destination)=local_path {let _=std::fs::remove_file(&saved_path);Ok(format!("Recording saved: {}",destination.display()))} else {match save_recording(&saved_path) {Ok(Some(destination))=>{let _=std::fs::remove_file(&saved_path);Ok(format!("Recording saved: {}",destination.display()))},Ok(None)=>Err(format!("Save cancelled. Recording kept at {}",saved_path.display())),Err(error)=>Err(format!("{error} Recording kept at {}",saved_path.display()))}}
 }).await.map_err(|e|e.to_string())?;
 let _=app.emit("recording-status","idle");if let Some(controls)=app.get_webview_window("recording-controls"){let _=controls.close();}result
}

#[tauri::command] pub async fn stop_region_recording(window:WebviewWindow,app:tauri::AppHandle)->Result<String,String>{let result=stop(app.clone()).await;if window.label()=="recording-controls" {if let Err(error)=&result {crate::selection::show_capture_error(error.clone()).await;}}if let Some(controls)=app.get_webview_window("recording-controls"){let _=controls.close();}result}

#[tauri::command] pub async fn cancel_region_recording(app:tauri::AppHandle)->Result<(),String>{
 let path={let state=app.state::<RecordingState>();let mut active=state.active.lock().map_err(|_|"Recording state unavailable")?;active.take().ok_or("No recording is in progress.")?};
 close_outline();
 if let Ok(mut started)=app.state::<RecordingState>().started.lock(){*started=None;}
 if let Some(window)=app.get_webview_window("recording-controls") {let _=window.hide();}
 let result=tauri::async_runtime::spawn_blocking(move || {let mut error=vec![0u16;2048];let code=unsafe{serashot_record_stop(error.as_mut_ptr(),error.len() as i32)};if code!=0{return Err(format!("Could not cancel recording (error {code}). Recording kept at {}",path.display()))}std::fs::remove_file(&path).map_err(|e|format!("Could not remove cancelled recording {}: {e}",path.display()))}).await.map_err(|e|e.to_string())?;
 let _=app.emit("recording-status","idle");if let Err(error)=&result {crate::selection::show_capture_error(error.clone()).await;}if let Some(controls)=app.get_webview_window("recording-controls"){let _=controls.close();}result
}

#[cfg(test)] mod tests {
 use super::*;
 #[test] fn desktop_region_converts_and_validates_monitor_coordinates(){
  let left=crate::DisplayBounds{left:-1920,top:-200,width:1920,height:1080};
  assert_eq!(desktop_region(left,100,50,320,240).unwrap(),(-1820,-150));
  assert_eq!(desktop_region(left,1918,1078,2,2).unwrap(),(-2,878));
  assert!(desktop_region(left,-1,0,10,10).is_err());assert!(desktop_region(left,1919,0,2,2).is_err());assert!(desktop_region(left,0,0,i32::MAX,2).is_err());
  let right=crate::DisplayBounds{left:1920,top:0,width:2560,height:1440};assert_eq!(desktop_region(right,20,30,100,80).unwrap(),(1940,30));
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
