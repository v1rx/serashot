use tauri::{Manager,WindowEvent,menu::{Menu,MenuItem},tray::{TrayIconBuilder,TrayIconEvent,MouseButton}};
use std::sync::{Arc,Mutex,atomic::{AtomicBool,AtomicU64,Ordering}};

#[derive(Default)]
pub struct UploadState { next:AtomicU64, active:Mutex<std::collections::BTreeMap<u64,ActiveUpload>>, cancel_item:Mutex<Option<MenuItem<tauri::Wry>>>, recording_item:Mutex<Option<MenuItem<tauri::Wry>>> }
struct ActiveUpload { percent:u8, cancelled:Arc<AtomicBool> }
pub struct UploadProgress { app:tauri::AppHandle, id:u64, total:u64, sent:u64, last:u8, cancelled:Arc<AtomicBool>, queue_id:Option<String> }
impl UploadProgress {
 pub fn new(app:tauri::AppHandle,total:u64,queue_id:Option<String>)->Self { let state=app.state::<UploadState>(); let id=state.next.fetch_add(1,Ordering::Relaxed);let cancelled=queue_id.as_deref().and_then(|id|crate::upload_queue::cancellation_flag(&app,id)).unwrap_or_else(||Arc::new(AtomicBool::new(false))); if let Ok(mut active)=state.active.lock(){active.insert(id,ActiveUpload{percent:0,cancelled:cancelled.clone()});} if let Some(job)=queue_id.as_deref(){crate::upload_queue::attach_cancellation(&app,job,cancelled.clone());}update_progress_icon(&app); Self{app,id,total,sent:0,last:0,cancelled,queue_id} }
 pub fn cancellation_flag(&self)->Arc<AtomicBool> {self.cancelled.clone()}
 pub fn finish(&self)->bool {let state=self.app.state::<UploadState>();let was_cancelled=if let Ok(mut active)=state.active.lock(){let value=self.cancelled.load(Ordering::Acquire);active.remove(&self.id);value}else{self.cancelled.load(Ordering::Acquire)};update_progress_icon(&self.app);was_cancelled}
 pub fn begin_attempt(&mut self,attempt:u32,max:u32){self.sent=0;self.last=0;let state=self.app.state::<UploadState>();if let Ok(mut active)=state.active.lock(){if let Some(entry)=active.get_mut(&self.id){entry.percent=0;}}if let Some(id)=self.queue_id.as_deref(){crate::upload_queue::progress(&self.app,id,0,attempt,max,None);}update_progress_icon(&self.app);}
 pub fn retrying(&mut self,attempt:u32,max:u32,error:&str){if let Some(id)=self.queue_id.as_deref(){crate::upload_queue::progress(&self.app,id,0,attempt,max,Some(error));}}
 pub fn advance(&mut self,bytes:usize) {self.sent=self.sent.saturating_add(bytes as u64);let percent=if self.total==0 {100} else {((self.sent.min(self.total) as u128*100)/self.total as u128) as u8};if percent!=self.last {self.last=percent;let state=self.app.state::<UploadState>();if let Ok(mut active)=state.active.lock(){if let Some(entry)=active.get_mut(&self.id){entry.percent=percent;}}if let Some(id)=self.queue_id.as_deref(){crate::upload_queue::percent(&self.app,id,percent);}update_progress_icon(&self.app);}}
}
impl Drop for UploadProgress {fn drop(&mut self){let state=self.app.state::<UploadState>();if let Ok(mut active)=state.active.lock(){active.remove(&self.id);}update_progress_icon(&self.app);}}
fn progress_pixels(percent:u8)->Vec<u8> {
 // Draw for the native 16-pixel tray size, avoiding a blurred downscale from 32px.
 let glyphs:[[u8;9];11]=[[7,5,5,5,5,5,5,5,7],[2,6,2,2,2,2,2,2,7],[7,1,1,1,7,4,4,4,7],[7,1,1,1,7,1,1,1,7],[5,5,5,5,7,1,1,1,1],[7,4,4,4,7,1,1,1,7],[7,4,4,4,7,5,5,5,7],[7,1,1,1,2,2,2,2,2],[7,5,5,5,7,5,5,5,7],[7,5,5,5,7,1,1,1,7],[4,4,1,1,2,4,4,1,1]];
 let mut pixels=vec![0u8;16*16*4];for pixel in pixels.chunks_exact_mut(4){pixel.copy_from_slice(&[15,19,16,255]);}
 let text=format!("{}%",percent.min(100));let width=text.len()*4-1;let start=(16-width)/2;
 for (i,c) in text.chars().enumerate(){let glyph=if c=='%' {10} else {c.to_digit(10).unwrap() as usize};for row in 0..9 {for col in 0..3 {if glyphs[glyph][row]&(1<<(2-col))!=0 {let x=start+i*4+col;let y=3+row;let at=(y*16+x)*4;pixels[at..at+4].copy_from_slice(&[200,250,66,255]);}}}}
 pixels
}
fn update_progress_icon(app:&tauri::AppHandle) {let state=app.state::<UploadState>();let latest=state.active.lock().ok().and_then(|active|active.iter().next_back().map(|(_,p)|(p.percent,p.cancelled.load(Ordering::Acquire))));let item=state.cancel_item.lock().ok().and_then(|item|item.clone());if let Some(item)=item{let _=item.set_enabled(latest.is_some_and(|(_,cancelled)|!cancelled));}if let Some(tray)=app.tray_by_id("serashot") {if let Some((value,cancelled))=latest {let _=tray.set_icon(Some(tauri::image::Image::new_owned(progress_pixels(value),16,16)));let _=tray.set_tooltip(Some(if cancelled {"Serashot — cancelling upload".to_string()}else{format!("Serashot — uploading {value}%")}));}else {let _=tray.set_icon(app.default_window_icon().cloned());let _=tray.set_tooltip(Some("Serashot"));}}}
fn cancel_latest(app:&tauri::AppHandle){let state=app.state::<UploadState>();if let Ok(active)=state.active.lock(){if let Some((_,upload))=active.iter().next_back(){upload.cancelled.store(true,Ordering::Release);}}update_progress_icon(app);}
pub fn set_recording_active(app:&tauri::AppHandle,active:bool) {let state=app.state::<UploadState>();let item=state.recording_item.lock().ok().and_then(|item|item.clone());if let Some(item)=item{let _=item.set_enabled(active);}}
pub fn setup(app:&mut tauri::App)->tauri::Result<()> {
 let quit=MenuItem::with_id(app,"quit","Quit",true,None::<&str>)?;
 let stop=MenuItem::with_id(app,"stop_recording","Stop recording",false,None::<&str>)?;
 let cancel=MenuItem::with_id(app,"cancel_upload","Cancel upload",false,None::<&str>)?;
 if let Ok(mut item)=app.state::<UploadState>().cancel_item.lock(){*item=Some(cancel.clone());}
 if let Ok(mut item)=app.state::<UploadState>().recording_item.lock(){*item=Some(stop.clone());}
 let menu=Menu::with_items(app,&[&stop,&cancel,&quit])?;
 let icon=app.default_window_icon().cloned().ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound,"application tray icon unavailable"))?;
 TrayIconBuilder::with_id("serashot").icon(icon).tooltip("Serashot").menu(&menu).show_menu_on_left_click(false)
  .on_menu_event(|app,event| {match event.id().as_ref() {"quit"=>{crate::recording::close_outline();app.exit(0)},"cancel_upload"=>cancel_latest(app),"stop_recording"=>{let app=app.clone();tauri::async_runtime::spawn(async move {if let Err(error)=crate::recording::stop(app).await {crate::selection::show_capture_error(error).await;}});},_=>{}}})
  .on_tray_icon_event(|tray,event| {if let TrayIconEvent::DoubleClick{button:MouseButton::Left,..}=event {if let Some(window)=tray.app_handle().get_webview_window("main") {let _=window.show();let _=window.unminimize();let _=window.set_focus();}}})
  .build(app)?;
 Ok(())
}
pub fn on_window_event(window:&tauri::Window,event:&WindowEvent) {if window.label()=="main" {if let WindowEvent::CloseRequested{api,..}=event {api.prevent_close();let _=window.hide();}}}
#[cfg(test)] mod tests {use super::*;#[test] fn progress_icons_fit_and_change_at_key_values(){let zero=progress_pixels(0);let half=progress_pixels(50);let full=progress_pixels(100);assert_eq!(zero.len(),16*16*4);assert_ne!(zero,half);assert_ne!(half,full);assert_eq!(full,progress_pixels(255));assert!(full.chunks_exact(4).all(|p|p[3]==255));}}
