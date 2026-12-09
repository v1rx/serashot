#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod video_editor;
mod upload_queue;
mod conflict;
mod tray;
mod startup;
mod local;
mod history;
mod recording;
mod notifications;
mod selection;
mod clipboard;
mod editor;
mod hotkeys;
mod sftp;
mod openssh;
use base64::{engine::general_purpose::STANDARD, Engine};
use tauri::Manager;
use std::{ffi::c_void, ptr};

type Handle = *mut c_void;
#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub(crate) struct DisplayBounds {pub left:i32,pub top:i32,pub width:i32,pub height:i32}
#[repr(C)] #[derive(Clone,Copy)] struct Point {x:i32,y:i32}
#[repr(C)] struct MonitorRect {left:i32,top:i32,right:i32,bottom:i32}
#[repr(C)] struct MonitorInfo {size:u32,monitor:MonitorRect,work:MonitorRect,flags:u32}
#[repr(C)] struct BitmapInfoHeader { size:u32, width:i32, height:i32, planes:u16, bit_count:u16, compression:u32, size_image:u32, x_pels:i32, y_pels:i32, clr_used:u32, clr_important:u32 }
#[repr(C)] struct BitmapInfo { header: BitmapInfoHeader, colors:[u32;1] }
#[repr(C)] struct OpenFileName { size:u32, owner:Handle, instance:Handle, filter:*const u16, custom_filter:*mut u16, max_custom_filter:u32, filter_index:u32, file:*mut u16, max_file:u32, file_title:*mut u16, max_file_title:u32, initial_dir:*const u16, title:*const u16, flags:u32, file_offset:u16, file_extension:u16, default_ext:*const u16, custom_data:isize, hook:Handle, template:*const u16, reserved:Handle, reserved_size:u32, flags_ex:u32 }
#[link(name="user32")] extern "system" { fn RegisterClipboardFormatW(name:*const u16)->u32;fn GetCursorPos(point:*mut Point)->i32;fn MonitorFromPoint(point:Point,flags:u32)->Handle;fn GetMonitorInfoW(monitor:Handle,info:*mut MonitorInfo)->i32;fn GetDC(hwnd:Handle)->Handle; fn ReleaseDC(hwnd:Handle, dc:Handle)->i32; fn OpenClipboard(hwnd:Handle)->i32; fn EmptyClipboard()->i32; fn SetClipboardData(format:u32, memory:Handle)->Handle; fn CloseClipboard()->i32; }
#[link(name="gdi32")] extern "system" { fn CreateCompatibleDC(dc:Handle)->Handle; fn CreateCompatibleBitmap(dc:Handle,w:i32,h:i32)->Handle; fn SelectObject(dc:Handle,obj:Handle)->Handle; fn BitBlt(dst:Handle,x:i32,y:i32,w:i32,h:i32,src:Handle,sx:i32,sy:i32,rop:u32)->i32; fn GetDIBits(dc:Handle,bmp:Handle,start:u32,lines:u32,bits:*mut c_void,info:*mut BitmapInfo,usage:u32)->i32; fn DeleteObject(obj:Handle)->i32; fn DeleteDC(dc:Handle)->i32; }
#[link(name="kernel32")] extern "system" { fn GlobalAlloc(flags:u32,bytes:usize)->Handle; fn GlobalLock(memory:Handle)->Handle; fn GlobalUnlock(memory:Handle)->i32; fn GlobalFree(memory:Handle)->Handle; }
#[link(name="comdlg32")] extern "system" { fn GetSaveFileNameW(ofn:*mut OpenFileName)->i32; fn GetOpenFileNameW(ofn:*mut OpenFileName)->i32; fn CommDlgExtendedError()->u32; }
fn header(w:i32,h:i32)->BitmapInfoHeader { BitmapInfoHeader { size:40,width:w,height:h,planes:1,bit_count:32,compression:0,size_image:(w as u32)*(h.unsigned_abs())*4,x_pels:0,y_pels:0,clr_used:0,clr_important:0 } }
fn monitor_for_cursor()->Result<DisplayBounds,String>{unsafe{let mut point=Point{x:0,y:0};if GetCursorPos(&mut point)==0{return Err("Could not determine cursor position".into())}let monitor=MonitorFromPoint(point,2);if monitor.is_null(){return Err("Could not find the display under the cursor".into())}let mut info:MonitorInfo=std::mem::zeroed();info.size=std::mem::size_of::<MonitorInfo>() as u32;if GetMonitorInfoW(monitor,&mut info)==0{return Err("Could not read display bounds".into())}let r=info.monitor;let width=r.right.checked_sub(r.left).ok_or("Invalid display bounds")?;let height=r.bottom.checked_sub(r.top).ok_or("Invalid display bounds")?;if width<=0||height<=0{return Err("Invalid display bounds".into())}Ok(DisplayBounds{left:r.left,top:r.top,width,height})}}
fn capture_bitmap()->Result<Vec<u8>,String>{capture_bitmap_on(monitor_for_cursor()?)}
fn capture_bitmap_on(bounds:DisplayBounds)->Result<Vec<u8>,String> { unsafe {
 let w=bounds.width;let h=bounds.height;if w<=0||h<=0{return Err("Could not determine display size".into())}
 let screen=GetDC(ptr::null_mut()); if screen.is_null(){return Err("Could not access screen".into())} let dc=CreateCompatibleDC(screen); let bitmap=CreateCompatibleBitmap(screen,w,h);
 if dc.is_null() || bitmap.is_null(){ if !bitmap.is_null(){DeleteObject(bitmap);} if !dc.is_null(){DeleteDC(dc);} ReleaseDC(ptr::null_mut(),screen); return Err("Could not allocate screenshot".into()) }
 let old=SelectObject(dc,bitmap); let ok=BitBlt(dc,0,0,w,h,screen,bounds.left,bounds.top,0x40CC0020); SelectObject(dc,old);
 let mut pixels=vec![0u8; (w as usize)*(h as usize)*4]; let mut info=BitmapInfo {header:header(w,-h),colors:[0]}; let lines=if ok!=0 {GetDIBits(dc,bitmap,0,h as u32,pixels.as_mut_ptr().cast(),&mut info,0)} else {0}; DeleteObject(bitmap); DeleteDC(dc); ReleaseDC(ptr::null_mut(),screen);
 if lines!=h {return Err("Screen capture failed".into())} for pixel in pixels.chunks_exact_mut(4) { pixel[3]=255; }
 let size=54+pixels.len(); let mut bmp=Vec::with_capacity(size); bmp.extend_from_slice(b"BM"); bmp.extend_from_slice(&(size as u32).to_le_bytes()); bmp.extend_from_slice(&[0;4]); bmp.extend_from_slice(&54u32.to_le_bytes()); let hdr=header(w,-h); bmp.extend_from_slice(std::slice::from_raw_parts((&hdr as *const BitmapInfoHeader).cast::<u8>(),40)); bmp.extend_from_slice(&pixels); Ok(bmp)
} }
#[tauri::command] fn capture()->Result<tauri::ipc::Response,String> { capture_bitmap().map(tauri::ipc::Response::new) }
#[tauri::command] fn save_png(data:String)->Result<bool,String> { let bytes=STANDARD.decode(data).map_err(|e|e.to_string())?; unsafe { let mut file=vec![0u16;32768]; let name:Vec<u16>="Screenshot.png\0".encode_utf16().collect(); file[..name.len()].copy_from_slice(&name); let filter:Vec<u16>="PNG image\0*.png\0\0".encode_utf16().collect(); let ext:Vec<u16>="png\0".encode_utf16().collect(); let mut ofn:OpenFileName=std::mem::zeroed(); ofn.size=std::mem::size_of::<OpenFileName>() as u32; ofn.filter=filter.as_ptr(); ofn.filter_index=1; ofn.file=file.as_mut_ptr(); ofn.max_file=file.len() as u32; ofn.default_ext=ext.as_ptr(); ofn.flags=0x00000002|0x00000800|0x00080000; if GetSaveFileNameW(&mut ofn)==0 {let error=CommDlgExtendedError(); return if error==0 {Ok(false)} else {Err(format!("Save dialog failed: {error}"))}} let end=file.iter().position(|&c|c==0).unwrap_or(file.len()); let path=std::path::PathBuf::from(std::ffi::OsString::from_wide(&file[..end])); std::fs::write(path,bytes).map_err(|e|e.to_string())?; Ok(true) } }
use std::os::windows::ffi::OsStringExt;
#[tauri::command] fn copy_image(data:String,width:u32,height:u32)->Result<(),String> {
 let rgba=STANDARD.decode(data).map_err(|e|e.to_string())?;let len=(width as usize).checked_mul(height as usize).and_then(|n|n.checked_mul(4)).ok_or("Image too large")?;if width==0||height==0||width>i32::MAX as u32||height>i32::MAX as u32||rgba.len()!=len{return Err("Invalid image".into())}
 let png=if rgba.chunks_exact(4).any(|pixel|pixel[3]!=255){Some(clipboard::encode_png(width as usize,height as usize,&rgba)?)}else{None};let dib_size=len.checked_add(40).ok_or("Image too large")?;unsafe{
  let png_format=if png.is_some(){let name:Vec<u16>="PNG\0".encode_utf16().collect();let format=RegisterClipboardFormatW(name.as_ptr());if format==0{return Err("Could not register PNG clipboard format".into())}format}else{0};
  let dib=GlobalAlloc(2,dib_size);if dib.is_null(){return Err("Clipboard allocation failed".into())}let dib_ptr=GlobalLock(dib) as *mut u8;if dib_ptr.is_null(){GlobalFree(dib);return Err("Clipboard lock failed".into())}let hdr=header(width as i32,-(height as i32));ptr::copy_nonoverlapping((&hdr as *const BitmapInfoHeader).cast::<u8>(),dib_ptr,40);for(i,pixel)in rgba.chunks_exact(4).enumerate(){let q=dib_ptr.add(40+i*4);*q=pixel[2];*q.add(1)=pixel[1];*q.add(2)=pixel[0];*q.add(3)=pixel[3];}GlobalUnlock(dib);
  let png_mem=if let Some(png)=png.as_ref(){let memory=GlobalAlloc(2,png.len());if memory.is_null(){GlobalFree(dib);return Err("Clipboard allocation failed".into())}let png_ptr=GlobalLock(memory) as *mut u8;if png_ptr.is_null(){GlobalFree(memory);GlobalFree(dib);return Err("Clipboard lock failed".into())}ptr::copy_nonoverlapping(png.as_ptr(),png_ptr,png.len());GlobalUnlock(memory);memory}else{ptr::null_mut()};
  if OpenClipboard(ptr::null_mut())==0{if !png_mem.is_null(){GlobalFree(png_mem);}GlobalFree(dib);return Err("Clipboard is busy".into())}if EmptyClipboard()==0{CloseClipboard();if !png_mem.is_null(){GlobalFree(png_mem);}GlobalFree(dib);return Err("Could not copy image".into())}if !png_mem.is_null()&&SetClipboardData(png_format,png_mem).is_null(){CloseClipboard();GlobalFree(png_mem);GlobalFree(dib);return Err("Could not copy PNG image".into())}if SetClipboardData(8,dib).is_null(){CloseClipboard();GlobalFree(dib);return Err((if png_format==0{"Could not copy image"}else{"PNG copied, but could not add bitmap format"}).into())}CloseClipboard();Ok(())
 }
}
#[tauri::command] fn copy_text(text:String)->Result<(),String> { unsafe { let wide:Vec<u16>=text.encode_utf16().chain(std::iter::once(0)).collect(); let size=wide.len()*2; let mem=GlobalAlloc(2,size); if mem.is_null(){return Err("Clipboard allocation failed".into())} let p=GlobalLock(mem) as *mut u16; if p.is_null(){GlobalFree(mem);return Err("Clipboard lock failed".into())} ptr::copy_nonoverlapping(wide.as_ptr(),p,wide.len()); GlobalUnlock(mem); if OpenClipboard(ptr::null_mut())==0 {GlobalFree(mem);return Err("Clipboard is busy".into())} if EmptyClipboard()==0 || SetClipboardData(13,mem).is_null(){CloseClipboard();GlobalFree(mem);return Err("Could not copy link".into())} CloseClipboard(); Ok(()) } }
fn main() { tauri::Builder::default().plugin(tauri_plugin_global_shortcut::Builder::new().build()).manage(editor::EditorState::default()).manage(selection::SelectionState::default()).manage(notifications::NotificationState::default()).manage(tray::UploadState::default()).manage(hotkeys::HotkeyState::default()).manage(recording::RecordingState::default()).manage(video_editor::VideoEditorState::default()).manage(upload_queue::UploadQueueState::default()).manage(conflict::ConflictState::default()).on_window_event(tray::on_window_event).invoke_handler(tauri::generate_handler![capture,save_png,copy_image,sftp::load_settings,sftp::save_settings,sftp::upload_image,sftp::enqueue_capture_upload,sftp::choose_private_key,copy_text,editor::open_editor,editor::take_editor_capture,editor::list_editor_fonts,hotkeys::set_hotkeys,hotkeys::initialize_hotkeys,clipboard::upload_clipboard,clipboard::upload_dropped_file,clipboard::show_clipboard_error,selection::open_selection,selection::selection_is_video,selection::prepare_selection_window,selection::selection_windows,selection::take_selection_capture,selection::show_capture_error,conflict::conflict_filename,conflict::resolve_conflict,upload_queue::list_upload_queue,upload_queue::preview_queued_upload,upload_queue::retry_queued_upload,upload_queue::remove_queued_upload,upload_queue::cancel_queued_upload,video_editor::video_editor_source,video_editor::video_editor_frame_rate,video_editor::finish_video_editor,video_editor::cancel_video_editor,recording::prepare_recording_controls,recording::start_region_recording,recording::cancel_recording_selection,recording::recording_elapsed,recording::stop_region_recording,recording::cancel_region_recording,startup::get_startup,startup::set_startup,local::choose_local_folder,local::validate_local_folder,local::save_local_capture,history::load_upload_history,history::remove_history_entry,history::delete_history_remote,history::open_history_url,history::open_website,history::open_five_sh,history::preview_history_text,history::preview_history_cover,notifications::take_notification]).setup(|app| { tray::setup(app)?; if let Some(window)=app.get_webview_window("main") { window.set_title(&format!("Serashot v{}",app.package_info().version))?; if !std::env::args().any(|arg|arg=="--startup") { let _=window.show(); } } Ok(()) }).run(tauri::generate_context!()).expect("error running Serashot"); }

#[cfg(test)] mod monitor_capture_tests {
 use super::*;
 #[link(name="user32")] extern "system" {fn EnumDisplayMonitors(dc:Handle,clip:*const MonitorRect,callback:unsafe extern "system" fn(Handle,Handle,*const MonitorRect,isize)->i32,data:isize)->i32;fn SetThreadDpiAwarenessContext(context:Handle)->Handle;}
 #[link(name="gdi32")] extern "system" {fn GetPixel(dc:Handle,x:i32,y:i32)->u32;}
 unsafe extern "system" fn collect(_monitor:Handle,_dc:Handle,rect:*const MonitorRect,data:isize)->i32{let r=&*rect;(*(data as *mut Vec<DisplayBounds>)).push(DisplayBounds{left:r.left,top:r.top,width:r.right-r.left,height:r.bottom-r.top});1}
 #[test] #[ignore] fn capture_each_connected_monitor_without_opening_windows(){unsafe{
  let previous=SetThreadDpiAwarenessContext((-4isize) as Handle);let mut monitors=Vec::new();assert_ne!(EnumDisplayMonitors(ptr::null_mut(),ptr::null(),collect,(&mut monitors as *mut Vec<DisplayBounds>) as isize),0);assert!(!monitors.is_empty());let mut before=Point{x:0,y:0};let mut after=Point{x:0,y:0};assert_ne!(GetCursorPos(&mut before),0);let selected=monitor_for_cursor().expect("Could not find monitor under cursor");assert_ne!(GetCursorPos(&mut after),0);assert!(monitors.contains(&selected));if before.x==after.x&&before.y==after.y{assert!(before.x>=selected.left&&before.x<selected.left+selected.width&&before.y>=selected.top&&before.y<selected.top+selected.height)}
  let screen=GetDC(ptr::null_mut());assert!(!screen.is_null());
  for bounds in &monitors {let bmp=capture_bitmap_on(*bounds).expect("Monitor capture failed");let w=i32::from_le_bytes(bmp[18..22].try_into().unwrap());let h=i32::from_le_bytes(bmp[22..26].try_into().unwrap());assert_eq!((w,h),(bounds.width,-bounds.height));let mut matches=0;let mut valid=0;
   for fy in [1,3,5] {for fx in [1,3,5] {let x=bounds.width*fx/6;let y=bounds.height*fy/6;let color=GetPixel(screen,bounds.left+x,bounds.top+y);if color==u32::MAX{continue}valid+=1;let i=54+((y as usize*bounds.width as usize+x as usize)*4);if bmp[i+2]==(color&255) as u8&&bmp[i+1]==((color>>8)&255) as u8&&bmp[i]==((color>>16)&255) as u8{matches+=1;}}}
   assert!(valid>0&&matches>0,"Captured pixels did not match the selected display");println!("Monitor ({}, {}) {}x{}: {} of {} sampled pixels matched",bounds.left,bounds.top,bounds.width,bounds.height,matches,valid);
  }ReleaseDC(ptr::null_mut(),screen);if !previous.is_null(){SetThreadDpiAwarenessContext(previous);}
 }}
}
