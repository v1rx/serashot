use std::{collections::HashMap,os::windows::ffi::OsStrExt,path::{Path,PathBuf},sync::{Mutex,atomic::{AtomicU64,Ordering}}};
use tauri::{Manager,State,WebviewUrl,WebviewWindow,WebviewWindowBuilder};

struct VideoEdit { path:PathBuf, busy:bool }
#[derive(Default)] pub struct VideoEditorState { edits:Mutex<HashMap<String,VideoEdit>>, next:AtomicU64 }
extern "C" { fn serashot_video_frame_rate(input:*const u16,numerator:*mut u32,denominator:*mut u32)->i32; fn serashot_trim_video(input:*const u16,output:*const u16,start:i64,end:i64,error:*mut u16,error_capacity:i32)->i32; }
fn wide(path:&Path)->Vec<u16>{path.as_os_str().encode_wide().chain(std::iter::once(0)).collect()}

pub(crate) fn open_video_editor(app:&tauri::AppHandle,path:PathBuf)->Result<(),String>{
 let state=app.state::<VideoEditorState>();let label=format!("video-editor-{}",state.next.fetch_add(1,Ordering::Relaxed));
 app.asset_protocol_scope().allow_file(&path).map_err(|e|format!("Could not allow video preview: {e}"))?;
 state.edits.lock().map_err(|_|"Video editor state unavailable")?.insert(label.clone(),VideoEdit{path:path.clone(),busy:false});
 let created=WebviewWindowBuilder::new(app,&label,WebviewUrl::App("video-editor.html".into())).title("Serashot Video Editor").theme(Some(tauri::Theme::Dark)).inner_size(1000.0,720.0).min_inner_size(560.0,420.0).center().build();
 match created {Ok(window)=>{let app=app.clone();let key=label.clone();window.on_window_event(move |event| {if matches!(event,tauri::WindowEvent::Destroyed){if let Ok(mut edits)=app.state::<VideoEditorState>().edits.lock(){if let Some(edit)=edits.remove(&key){let _=app.asset_protocol_scope().forbid_file(edit.path);}}}});Ok(())},Err(error)=>{state.edits.lock().ok().map(|mut edits|edits.remove(&label));let _=app.asset_protocol_scope().forbid_file(path);Err(format!("Could not open video editor: {error}"))}}
}
#[tauri::command] pub fn video_editor_source(window:WebviewWindow,state:State<'_,VideoEditorState>)->Result<String,String>{
 let edits=state.edits.lock().map_err(|_|"Video editor state unavailable")?;let edit=edits.get(window.label()).ok_or("Recording is unavailable")?;Ok(edit.path.to_string_lossy().into_owned())
}
#[tauri::command] pub async fn video_editor_frame_rate(window:WebviewWindow,state:State<'_,VideoEditorState>)->Result<f64,String>{
 let path={let edits=state.edits.lock().map_err(|_|"Video editor state unavailable")?;edits.get(window.label()).ok_or("Recording is unavailable")?.path.clone()};
 tauri::async_runtime::spawn_blocking(move || {let (mut num,mut den)=(0u32,0u32);let code=unsafe{serashot_video_frame_rate(wide(&path).as_ptr(),&mut num,&mut den)};if code!=0||num==0||den==0{return Err(format!("Could not determine frame rate (error {code})."))}Ok(num as f64/den as f64)}).await.map_err(|e|format!("Could not read frame rate: {e}"))?
}
#[tauri::command] pub async fn finish_video_editor(window:WebviewWindow,app:tauri::AppHandle,start:f64,trim_end:f64)->Result<String,String>{
 if !start.is_finite()||!trim_end.is_finite()||start<0.0||trim_end<0.0||start>86400.0||trim_end>86400.0{return Err("Invalid trim range.".into())}
 let label=window.label().to_string();let path={let state=app.state::<VideoEditorState>();let mut edits=state.edits.lock().map_err(|_|"Video editor state unavailable")?;let edit=edits.get_mut(&label).ok_or("Recording is unavailable")?;if edit.busy{return Err("Video is already processing.".into())}edit.busy=true;edit.path.clone()};
 let source=path.clone();let process_app=app.clone();
 let result=async {
  let edited=if start>0.001||trim_end>0.001 {
   let input=source.clone();let stamp=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?.as_nanos();let output=source.with_extension(format!("trimmed-{stamp}.mp4"));let output_for_thread=output.clone();
   tauri::async_runtime::spawn_blocking(move || {
    std::fs::OpenOptions::new().write(true).create_new(true).open(&output_for_thread).map_err(|e|format!("Could not create trimmed video: {e}"))?;
    let mut error=vec![0u16;2048];let code=unsafe{serashot_trim_video(wide(&input).as_ptr(),wide(&output_for_thread).as_ptr(),(start*10_000_000.0).round() as i64,(trim_end*10_000_000.0).round() as i64,error.as_mut_ptr(),error.len() as i32)};
    if code!=0{let _=std::fs::remove_file(&output_for_thread);let n=error.iter().position(|&c|c==0).unwrap_or(error.len());return Err(format!("Could not trim video: {} (error {code}).",String::from_utf16_lossy(&error[..n])))}Ok(output_for_thread)
   }).await.map_err(|e|format!("Could not trim video: {e}"))??;output
  }else{source.clone()};
  let result=crate::recording::process_recorded_file(process_app,edited.clone(),crate::recording::StopIntent::Save).await;
  if result.is_ok()&&edited!=source {let _=std::fs::remove_file(&source);}result
 }.await;
 if result.is_ok(){let _=window.close();}else if let Ok(mut edits)=app.state::<VideoEditorState>().edits.lock(){if let Some(edit)=edits.get_mut(&label){edit.busy=false;}}
 result.map_err(|e|if path.exists(){format!("{e} Original recording kept at {}",path.display())}else{e})
}
#[tauri::command] pub fn cancel_video_editor(window:WebviewWindow,state:State<'_,VideoEditorState>)->Result<(),String>{
 let edits=state.edits.lock().map_err(|_|"Video editor state unavailable")?;let edit=edits.get(window.label()).ok_or("Recording is unavailable")?;if edit.busy{return Err("Video is processing.")?}let path=edit.path.clone();drop(edits);
 std::fs::remove_file(&path).map_err(|e|format!("Could not discard recording: {e}"))?;window.close().map_err(|e|e.to_string())
}
