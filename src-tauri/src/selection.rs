use std::sync::Mutex;
use tauri::{Manager,PhysicalPosition,PhysicalSize,State,WebviewUrl,WebviewWindow,WebviewWindowBuilder};
#[derive(Clone,serde::Serialize)] pub struct WindowRect { left:i32, top:i32, right:i32, bottom:i32 }
#[derive(Default)] pub struct SelectionState { image:Mutex<Option<Vec<u8>>>, video:Mutex<bool>, windows:Mutex<Vec<WindowRect>>, monitor:Mutex<Option<crate::DisplayBounds>> }
impl SelectionState {pub(crate) fn monitor(&self)->Result<crate::DisplayBounds,String>{self.monitor.lock().map_err(|_|"Selection state unavailable")?.ok_or_else(||"Selection display is unavailable".into())}}
#[repr(C)] struct Rect {left:i32,top:i32,right:i32,bottom:i32}
#[link(name="user32")] extern "system" {fn EnumWindows(callback:unsafe extern "system" fn(*mut std::ffi::c_void,isize)->i32,param:isize)->i32;fn IsWindowVisible(hwnd:*mut std::ffi::c_void)->i32;fn IsIconic(hwnd:*mut std::ffi::c_void)->i32;fn GetWindowRect(hwnd:*mut std::ffi::c_void,rect:*mut Rect)->i32;fn GetWindowLongW(hwnd:*mut std::ffi::c_void,index:i32)->i32;fn GetShellWindow()->*mut std::ffi::c_void;}
#[link(name="dwmapi")] extern "system" {fn DwmGetWindowAttribute(hwnd:*mut std::ffi::c_void,attribute:u32,value:*mut std::ffi::c_void,size:u32)->i32;}
fn visible_windows()->Vec<WindowRect>{
 unsafe extern "system" fn collect(hwnd:*mut std::ffi::c_void,param:isize)->i32 {let list=&mut *(param as *mut Vec<WindowRect>);if IsWindowVisible(hwnd)==0||IsIconic(hwnd)!=0||hwnd==GetShellWindow()||GetWindowLongW(hwnd,-20)&0x80!=0{return 1}let mut cloaked=0u32;if DwmGetWindowAttribute(hwnd,14,(&mut cloaked as *mut u32).cast(),4)==0&&cloaked!=0{return 1}let mut r=Rect{left:0,top:0,right:0,bottom:0};if DwmGetWindowAttribute(hwnd,9,(&mut r as *mut Rect).cast(),std::mem::size_of::<Rect>() as u32)!=0&&GetWindowRect(hwnd,&mut r)==0{return 1}if r.right>r.left&&r.bottom>r.top{list.push(WindowRect{left:r.left,top:r.top,right:r.right,bottom:r.bottom});}1}
 let mut list=Vec::new();unsafe{EnumWindows(collect,(&mut list as *mut Vec<WindowRect>) as isize);}list
}
fn monitor_relative(r:WindowRect,monitor:crate::DisplayBounds)->WindowRect{WindowRect{left:r.left-monitor.left,top:r.top-monitor.top,right:r.right-monitor.left,bottom:r.bottom-monitor.top}}
#[tauri::command] pub async fn open_selection(app:tauri::AppHandle,state:State<'_,SelectionState>,video:Option<bool>)->Result<(),String> {
 if app.get_webview_window("selection").is_some(){return Err("Region selection is already open".into())}
 let monitor=crate::monitor_for_cursor()?;let bytes=crate::capture_bitmap_on(monitor)?;
 *state.windows.lock().map_err(|_|"Selection state is unavailable")?=visible_windows().into_iter().map(|r|monitor_relative(r,monitor)).collect();
 *state.image.lock().map_err(|_|"Selection state is unavailable")?=Some(bytes);
 *state.video.lock().map_err(|_|"Selection state is unavailable")?=video.unwrap_or(false);
 *state.monitor.lock().map_err(|_|"Selection state is unavailable")?=Some(monitor);
 let window=WebviewWindowBuilder::new(&app,"selection",WebviewUrl::App("selection.html".into()))
  .title("Serashot Region Selection").theme(Some(tauri::Theme::Dark)).position(0.0,0.0).decorations(false).resizable(false).always_on_top(true).skip_taskbar(true).visible(false).build();
 match window {Ok(_)=>Ok(()),Err(e)=>{if let Ok(mut image)=state.image.lock(){*image=None;}Err(format!("Could not open region selection: {e}"))}}
}
#[tauri::command] pub fn prepare_selection_window(window:WebviewWindow,state:State<'_,SelectionState>)->Result<(),String>{if window.label()!="selection"{return Err("Invalid selection window".into())}let bounds=state.monitor()?;window.set_position(PhysicalPosition::new(bounds.left,bounds.top)).map_err(|e|format!("Could not position selection: {e}"))?;window.set_size(PhysicalSize::new(bounds.width as u32,bounds.height as u32)).map_err(|e|format!("Could not size selection: {e}"))?;Ok(())}
#[tauri::command] pub fn selection_windows(window:WebviewWindow,state:State<'_,SelectionState>)->Result<Vec<WindowRect>,String>{if window.label()!="selection"{return Err("Invalid selection window".into())}Ok(state.windows.lock().map_err(|_|"Selection state unavailable")?.clone())}
#[tauri::command] pub fn selection_is_video(window:WebviewWindow,state:State<'_,SelectionState>)->Result<bool,String> {if window.label()!="selection" {return Err("Invalid selection window".into())}Ok(*state.video.lock().map_err(|_|"Selection state unavailable")?)}
#[tauri::command] pub fn take_selection_capture(window:WebviewWindow,state:State<'_,SelectionState>)->Result<tauri::ipc::Response,String> {
 if window.label()!="selection" {return Err("Invalid selection window".into())}
 state.image.lock().map_err(|_|"Selection state is unavailable".to_string())?.take().map(tauri::ipc::Response::new).ok_or("Selection image is unavailable".into())
}
#[link(name="user32")] extern "system" {fn MessageBoxW(hwnd:*mut std::ffi::c_void,text:*const u16,title:*const u16,flags:u32)->i32;}
#[tauri::command] pub async fn show_capture_error(message:String) {let _=tauri::async_runtime::spawn_blocking(move || {let msg:Vec<u16>=message.encode_utf16().chain(std::iter::once(0)).collect();let title:Vec<u16>="Serashot capture\0".encode_utf16().collect();unsafe{MessageBoxW(std::ptr::null_mut(),msg.as_ptr(),title.as_ptr(),0x10);}}).await;}

#[cfg(test)] mod tests{use super::*;#[test] fn window_coordinates_are_relative_to_selected_monitor(){let m=crate::DisplayBounds{left:-1920,top:-1080,width:1920,height:1080};let r=monitor_relative(WindowRect{left:-1800,top:-1000,right:-100,bottom:-100},m);assert_eq!((r.left,r.top,r.right,r.bottom),(120,80,1820,980));let r=monitor_relative(WindowRect{left:-2000,top:-1200,right:-1800,bottom:-900},m);assert_eq!((r.left,r.top,r.right,r.bottom),(-80,-120,120,180));}}
