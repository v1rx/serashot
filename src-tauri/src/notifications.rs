use std::{collections::HashMap,sync::{Mutex,atomic::{AtomicU64,Ordering}}};
use tauri::{Manager,State,WebviewUrl,WebviewWindow,WebviewWindowBuilder};
use crate::sftp::SftpSettings;
#[derive(serde::Serialize)] #[serde(rename_all="camelCase")]
pub struct Notification { success:bool, size:Option<u64>, thumbnail:Option<String> }
#[derive(Default)] pub struct NotificationState { messages:Mutex<HashMap<String,Notification>>, next:AtomicU64 }
#[link(name="user32")] extern "system" {fn MessageBeep(kind:u32)->i32;}
pub fn notify(app:tauri::AppHandle,settings:&SftpSettings,success:bool,size:Option<u64>,thumbnail:Option<String>) {
 let sound=settings.notification_sound;let popup=settings.notification_popup;if !sound&&!popup{return}
 tauri::async_runtime::spawn(async move {
  if sound {let _=tauri::async_runtime::spawn_blocking(move || unsafe{MessageBeep(if success {0x40}else{0x10})}).await;}
  if popup {if let Err(error)=show(&app,Notification{success,size,thumbnail}){eprintln!("Could not show upload notification: {error}");}}
 });
}
fn show(app:&tauri::AppHandle,message:Notification)->Result<(),String> {
 let state=app.state::<NotificationState>();let label=format!("notification-{}",state.next.fetch_add(1,Ordering::Relaxed));
 let monitor=app.primary_monitor().map_err(|e|e.to_string())?.ok_or("No display available")?;let area=monitor.work_area();let scale=monitor.scale_factor();let width=360.0;let height=if message.thumbnail.is_some(){262.0}else{102.0};let x=(area.position.x as f64+area.size.width as f64)/scale-width-18.0;let y=(area.position.y as f64+area.size.height as f64)/scale-height-18.0;
 state.messages.lock().map_err(|_|"Notification state unavailable")?.insert(label.clone(),message);
 let window=WebviewWindowBuilder::new(app,&label,WebviewUrl::App("notification.html".into())).title("Serashot upload").theme(Some(tauri::Theme::Dark)).inner_size(width,height).position(x,y).decorations(false).resizable(false).always_on_top(true).skip_taskbar(true).focused(false).focusable(false).visible(false).build();
 match window {Ok(_)=>Ok(()),Err(e)=>{if let Ok(mut messages)=state.messages.lock(){messages.remove(&label);}Err(e.to_string())}}
}
#[tauri::command] pub fn take_notification(window:WebviewWindow,state:State<'_,NotificationState>)->Result<Notification,String> {state.messages.lock().map_err(|_|"Notification state unavailable".to_string())?.remove(window.label()).ok_or("Notification unavailable".into())}
