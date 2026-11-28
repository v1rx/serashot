use tauri::Emitter;
use tauri_plugin_global_shortcut::{GlobalShortcutExt,ShortcutState};
use crate::sftp::{load_settings,save_settings};
fn install(app:&tauri::AppHandle,region:&str,full:&str,video:&str,clipboard:&str)->Result<(),String> {
 for (key,kind) in [(region,"region"),(full,"full"),(video,"video"),(clipboard,"clipboard")] {if !key.is_empty(){app.global_shortcut().on_shortcut(key,move |app,_,event| {if event.state==ShortcutState::Pressed {let _=app.emit_to("main","capture-hotkey",kind);}}).map_err(|e|format!("Could not register {kind} shortcut: {e}"))?;}} Ok(())
}
#[tauri::command] pub async fn initialize_hotkeys(app:tauri::AppHandle)->Result<(),String> {let s=load_settings()?; install(&app,&s.region_hotkey,&s.full_hotkey,&s.video_hotkey,&s.clipboard_hotkey)}
#[tauri::command] pub async fn set_hotkeys(app:tauri::AppHandle,region:String,full:String,video:String,clipboard:String)->Result<(),String> {
 let keys=[region.as_str(),full.as_str(),video.as_str(),clipboard.as_str()];for i in 0..keys.len(){for j in i+1..keys.len(){if !keys[i].is_empty() && keys[i]==keys[j]{return Err("Choose a different shortcut for each action.".into())}}}
 let mut settings=load_settings()?;let old_region=settings.region_hotkey.clone();let old_full=settings.full_hotkey.clone();let old_video=settings.video_hotkey.clone();let old_clipboard=settings.clipboard_hotkey.clone();
 app.global_shortcut().unregister_all().map_err(|e|e.to_string())?;
 if let Err(error)=install(&app,&region,&full,&video,&clipboard) {let _=app.global_shortcut().unregister_all();let _=install(&app,&old_region,&old_full,&old_video,&old_clipboard);return Err(error)}
 settings.region_hotkey=region;settings.full_hotkey=full;settings.video_hotkey=video;settings.clipboard_hotkey=clipboard;
 if let Err(error)=save_settings(settings) {let _=app.global_shortcut().unregister_all();let _=install(&app,&old_region,&old_full,&old_video,&old_clipboard);return Err(error)}
 Ok(())
}
