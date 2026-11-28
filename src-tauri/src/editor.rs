use std::{collections::HashMap,sync::{Mutex,atomic::{AtomicU64,Ordering}}};
use tauri::{State,WebviewUrl,WebviewWindow,WebviewWindowBuilder};
#[derive(Default)] pub struct EditorState { images:Mutex<HashMap<String,String>>, next:AtomicU64 }
#[tauri::command] pub async fn open_editor(app:tauri::AppHandle,state:State<'_,EditorState>,data:String)->Result<(),String> {
 let label=format!("editor-{}",state.next.fetch_add(1,Ordering::Relaxed));
 state.images.lock().map_err(|_|"Editor state is unavailable")?.insert(label.clone(),data);
 match WebviewWindowBuilder::new(&app,&label,WebviewUrl::App("editor.html".into())).title("Serashot Editor").theme(Some(tauri::Theme::Dark)).inner_size(1000.0,720.0).min_inner_size(500.0,350.0).center().build() {Ok(_)=>Ok(()),Err(e)=>{state.images.lock().ok().map(|mut m|m.remove(&label));Err(format!("Could not open editor: {e}"))}}
}
#[tauri::command] pub fn take_editor_capture(window:WebviewWindow,state:State<'_,EditorState>)->Result<String,String> { state.images.lock().map_err(|_|"Editor state is unavailable".to_string())?.remove(window.label()).ok_or("Editor image is unavailable".into()) }

#[repr(C)]
struct LogFont { height:i32,width:i32,escapement:i32,orientation:i32,weight:i32,italic:u8,underline:u8,strike_out:u8,char_set:u8,out_precision:u8,clip_precision:u8,quality:u8,pitch_and_family:u8,face_name:[u16;32] }
#[link(name="gdi32")] extern "system" {fn EnumFontFamiliesExW(dc:*mut std::ffi::c_void,font:*const LogFont,callback:Option<unsafe extern "system" fn(*const LogFont,*const std::ffi::c_void,u32,isize)->i32>,context:isize,flags:u32)->i32;}
unsafe extern "system" fn collect_font(font:*const LogFont,_metric:*const std::ffi::c_void,_kind:u32,context:isize)->i32 {
 let font=&*font;let end=font.face_name.iter().position(|&c|c==0).unwrap_or(font.face_name.len());let name=String::from_utf16_lossy(&font.face_name[..end]);
 if !name.is_empty()&&!name.starts_with('@'){(*(context as *mut Vec<String>)).push(name);}1
}
#[tauri::command] pub fn list_editor_fonts()->Result<Vec<String>,String>{unsafe {
 let dc=crate::GetDC(std::ptr::null_mut());if dc.is_null(){return Err("Could not access Windows fonts".into())}
 let mut font:LogFont=std::mem::zeroed();font.char_set=1;let mut names:Vec<String>=Vec::new();EnumFontFamiliesExW(dc,&font,Some(collect_font),(&mut names as *mut Vec<String>) as isize,0);crate::ReleaseDC(std::ptr::null_mut(),dc);
 names.sort_by_cached_key(|name|name.to_lowercase());names.dedup_by(|a,b|a.eq_ignore_ascii_case(b));if names.is_empty(){return Err("No Windows fonts were found".into())}Ok(names)
}}

#[cfg(test)] mod tests {#[test] fn enumerates_windows_font_families(){let fonts=super::list_editor_fonts().expect("Could not enumerate fonts");assert!(!fonts.is_empty());assert!(fonts.iter().all(|name|!name.is_empty()&&!name.starts_with('@')));}}
