use std::{io::{Read,Write},path::{Path,PathBuf}};
use base64::{engine::general_purpose::STANDARD,Engine};

#[tauri::command]
pub fn validate_local_folder(path:String)->Result<(),String>{let dir=Path::new(path.trim());if !dir.is_absolute()||!dir.is_dir(){return Err("Choose an existing absolute folder for local captures in Settings.".into())}Ok(())}
pub(crate) fn save_copy(settings:&crate::sftp::SftpSettings,extension:&str,mut input:impl Read)->Result<PathBuf,String>{
 let dir=Path::new(settings.local_directory.trim());
 validate_local_folder(settings.local_directory.clone())?;
 for _ in 0..20 {let name=crate::sftp::make_name(&settings.filename,extension)?;let path=dir.join(name);match std::fs::OpenOptions::new().write(true).create_new(true).open(&path){Ok(mut file)=>{if let Err(e)=std::io::copy(&mut input,&mut file).and_then(|_|file.flush()){drop(file);let _=std::fs::remove_file(&path);return Err(format!("Could not save local capture: {e}"))}return Ok(path)},Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>continue,Err(e)=>return Err(format!("Could not save local capture: {e}"))}}
 Err("Could not choose an unused local filename.".into())
}
#[tauri::command]
pub async fn save_local_capture(data:String)->Result<String,String>{tauri::async_runtime::spawn_blocking(move||{let settings=crate::sftp::load_settings()?;if !settings.local_save{return Err("Local saving is disabled".into())}let data=STANDARD.decode(data).map_err(|e|e.to_string())?;save_copy(&settings,"png",data.as_slice()).map(|p|p.to_string_lossy().into_owned())}).await.map_err(|e|e.to_string())?}

#[repr(C)] struct BrowseInfo {owner:*mut std::ffi::c_void,root:*const std::ffi::c_void,display_name:*mut u16,title:*const u16,flags:u32,callback:*const std::ffi::c_void,param:isize,image:i32}
#[link(name="shell32")] extern "system" {fn SHBrowseForFolderW(info:*mut BrowseInfo)->*mut std::ffi::c_void;fn SHGetPathFromIDListW(pidl:*const std::ffi::c_void,path:*mut u16)->i32;}
#[link(name="ole32")] extern "system" {fn CoInitializeEx(reserved:*mut std::ffi::c_void,flags:u32)->i32;fn CoUninitialize();fn CoTaskMemFree(p:*mut std::ffi::c_void);}
#[tauri::command]
pub async fn choose_local_folder()->Result<Option<String>,String>{tauri::async_runtime::spawn_blocking(||std::thread::spawn(||unsafe{
 let result=CoInitializeEx(std::ptr::null_mut(),2);if result<0{return Err(format!("Could not open folder picker ({result:#x})."))}
 let title:Vec<u16>="Choose a folder for Serashot captures\0".encode_utf16().collect();let mut display_name=vec![0u16;260];let mut info=BrowseInfo{owner:std::ptr::null_mut(),root:std::ptr::null(),display_name:display_name.as_mut_ptr(),title:title.as_ptr(),flags:0x1|0x40,callback:std::ptr::null(),param:0,image:0};
 let pidl=SHBrowseForFolderW(&mut info);if pidl.is_null(){CoUninitialize();return Ok(None)}let mut path=vec![0u16;260];let ok=SHGetPathFromIDListW(pidl,path.as_mut_ptr());CoTaskMemFree(pidl);CoUninitialize();if ok==0{return Err("Could not read the selected folder.".into())}let end=path.iter().position(|&c|c==0).unwrap_or(path.len());Ok(Some(String::from_utf16_lossy(&path[..end])))
}).join().map_err(|_|"Folder picker failed")?).await.map_err(|e|e.to_string())?}

#[cfg(test)] mod tests {
 use super::*;
 #[test] fn local_saves_do_not_overwrite_and_invalid_folders_fail(){
  let folder=std::env::current_dir().unwrap().join("target").join(format!("serashot-local-test-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));std::fs::create_dir(&folder).unwrap();
  let settings=crate::sftp::SftpSettings{local_directory:folder.to_string_lossy().into_owned(),filename:crate::sftp::FilenameSettings{pattern:"L9L9".into()},..Default::default()};
  let first=save_copy(&settings,"png",&b"first"[..]).unwrap();let second=save_copy(&settings,"png",&b"second"[..]).unwrap();assert_ne!(first,second);assert_eq!(std::fs::read(&first).unwrap(),b"first");assert_eq!(std::fs::read(&second).unwrap(),b"second");std::fs::remove_file(first).unwrap();std::fs::remove_file(second).unwrap();std::fs::remove_dir(&folder).unwrap();assert!(validate_local_folder(folder.to_string_lossy().into_owned()).is_err());
 }
 #[test] fn older_settings_keep_recording_defaults(){let settings:crate::sftp::SftpSettings=serde_json::from_str("{}").unwrap();assert_eq!(settings.recording_fps,30);assert_eq!(settings.recording_quality,70);assert!(settings.recording_audio);assert!(!settings.local_save);}
}
