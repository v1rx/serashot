use winreg::{enums::{HKEY_CURRENT_USER,KEY_READ,KEY_SET_VALUE},RegKey};
const RUN_KEY:&str=r"Software\Microsoft\Windows\CurrentVersion\Run";
const VALUE:&str="Serashot";
fn command()->Result<String,String>{let exe=std::env::current_exe().map_err(|e|e.to_string())?;Ok(format!("\"{}\" --startup",exe.display()))}
#[tauri::command]
pub fn get_startup()->Result<bool,String>{let hkcu=RegKey::predef(HKEY_CURRENT_USER);let key=match hkcu.open_subkey_with_flags(RUN_KEY,KEY_READ){Ok(key)=>key,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(false),Err(e)=>return Err(e.to_string())};match key.get_value::<String,_>(VALUE){Ok(value)=>Ok(value.eq_ignore_ascii_case(&command()?)),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(false),Err(e)=>Err(e.to_string())}}
#[tauri::command]
pub fn set_startup(enabled:bool)->Result<(),String>{let hkcu=RegKey::predef(HKEY_CURRENT_USER);if enabled{let(key,_)=hkcu.create_subkey(RUN_KEY).map_err(|e|e.to_string())?;key.set_value(VALUE,&command()?).map_err(|e|e.to_string())}else{let key=match hkcu.open_subkey_with_flags(RUN_KEY,KEY_SET_VALUE){Ok(key)=>key,Err(e) if e.kind()==std::io::ErrorKind::NotFound=>return Ok(()),Err(e)=>return Err(e.to_string())};match key.delete_value(VALUE){Ok(())=>Ok(()),Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Ok(()),Err(e)=>Err(e.to_string())}}}
