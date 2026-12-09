use std::{io::{Read,Write,Seek,SeekFrom,Cursor}, net::{TcpStream, ToSocketAddrs}, path::Path, ptr, time::Duration};
use serde::{Deserialize, Serialize};
use base64::{engine::general_purpose::STANDARD, Engine};
use ssh2::{Session, OpenFlags, OpenType, HashType};

#[derive(Clone, Serialize, Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct FilenameSettings { pub pattern:String }
impl Default for FilenameSettings { fn default()->Self { Self {pattern:"L9L9".into()} } }
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all="camelCase")]
pub struct SftpSettings { pub name:String, pub host:String, pub port:u16, pub username:String, pub password:String, pub directory:String, pub url:String, pub key:String, pub passphrase:String, pub enabled:bool, pub filename:FilenameSettings, #[serde(default="default_true")] pub editor_enabled:bool, pub video_editor_enabled:bool, pub region_hotkey:String, pub full_hotkey:String, pub video_hotkey:String, pub clipboard_hotkey:String, pub notification_sound:bool, pub notification_popup:bool, pub notification_thumbnail:bool, pub history_thumbnails:bool, pub history_grid:bool, pub local_save:bool, pub local_directory:String, #[serde(default="default_recording_fps")] pub recording_fps:u32, #[serde(default="default_recording_quality")] pub recording_quality:u32, #[serde(default="default_true")] pub recording_audio:bool, pub upload:UploadSettings }
#[derive(Clone,Serialize,Deserialize)]
#[serde(default,rename_all="camelCase")]
pub struct UploadSettings {pub small_buffer_bytes:u32,pub large_buffer_bytes:u32,pub cutoff_mib:u32,pub max_retries:u32}
impl Default for UploadSettings {fn default()->Self{Self{small_buffer_bytes:32*1024,large_buffer_bytes:256*1024,cutoff_mib:2,max_retries:0}}}
impl UploadSettings {fn validate(&self)->Result<(),String>{if !(1..=16*1024*1024).contains(&self.small_buffer_bytes)||!(1..=16*1024*1024).contains(&self.large_buffer_bytes){return Err("Upload buffers must be between 1 and 16,777,216 bytes.".into())}if self.max_retries>20{return Err("Automatic retries must be between 0 and 20.".into())}if !(1..=65_536).contains(&self.cutoff_mib){return Err("The upload size cutoff must be between 1 and 65,536 MiB.".into())}Ok(())}}
fn default_true()->bool { true }
fn default_recording_fps()->u32 { 30 }
fn default_recording_quality()->u32 { 70 }
#[repr(C)] struct Blob { size:u32, data:*mut u8 }
#[link(name="crypt32")] extern "system" { fn CryptProtectData(input:*mut Blob, description:*const u16, entropy:*mut Blob, reserved:*mut std::ffi::c_void, prompt:*mut std::ffi::c_void, flags:u32, output:*mut Blob)->i32; fn CryptUnprotectData(input:*mut Blob, description:*mut *mut u16, entropy:*mut Blob, reserved:*mut std::ffi::c_void, prompt:*mut std::ffi::c_void, flags:u32, output:*mut Blob)->i32; }
#[link(name="kernel32")] extern "system" { fn LocalFree(memory:*mut std::ffi::c_void)->*mut std::ffi::c_void; }
#[link(name="bcrypt")] extern "system" { fn BCryptGenRandom(algorithm:*mut std::ffi::c_void, buffer:*mut u8, count:u32, flags:u32)->i32; }
fn config_path(name:&str)->Result<std::path::PathBuf,String> { let root=std::env::var_os("LOCALAPPDATA").ok_or("LOCALAPPDATA is unavailable")?; let path=std::path::PathBuf::from(root).join("Serashot"); std::fs::create_dir_all(&path).map_err(|e|e.to_string())?; Ok(path.join(name)) }
fn crypt(data:&[u8],protect:bool)->Result<Vec<u8>,String> { unsafe { let mut input=Blob {size:data.len() as u32,data:data.as_ptr() as *mut u8}; let mut output=Blob{size:0,data:ptr::null_mut()}; let ok=if protect { CryptProtectData(&mut input,ptr::null(),ptr::null_mut(),ptr::null_mut(),ptr::null_mut(),1,&mut output) } else { CryptUnprotectData(&mut input,ptr::null_mut(),ptr::null_mut(),ptr::null_mut(),ptr::null_mut(),1,&mut output) }; if ok==0 {return Err("Windows could not protect or unlock the SFTP settings".into())} let result=std::slice::from_raw_parts(output.data,output.size as usize).to_vec(); LocalFree(output.data.cast()); Ok(result) } }
pub(crate) fn save_encrypted<T:Serialize>(name:&str,value:&T)->Result<(),String> { let json=serde_json::to_vec(value).map_err(|e|e.to_string())?; let encrypted=crypt(&json,true)?; std::fs::write(config_path(name)?,encrypted).map_err(|e|e.to_string()) }
pub(crate) fn save_encrypted_atomic<T:Serialize>(name:&str,value:&T)->Result<(),String> {
 let path=config_path(name)?;save_encrypted_atomic_to_path(&path,value)
}
fn save_encrypted_atomic_to_path<T:Serialize>(path:&Path,value:&T)->Result<(),String> {
 use std::os::windows::ffi::OsStrExt;
 #[link(name="kernel32")] extern "system" {fn MoveFileExW(existing:*const u16,new_name:*const u16,flags:u32)->i32;}
 let json=serde_json::to_vec(value).map_err(|e|e.to_string())?;let encrypted=crypt(&json,true)?;
 let temp=path.with_extension(format!("tmp-{}",std::process::id()));std::fs::write(&temp,encrypted).map_err(|e|e.to_string())?;
 let from:Vec<u16>=temp.as_os_str().encode_wide().chain(std::iter::once(0)).collect();let to:Vec<u16>=path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
 if unsafe{MoveFileExW(from.as_ptr(),to.as_ptr(),0x1|0x8)}==0 {let error=std::io::Error::last_os_error();let _=std::fs::remove_file(temp);return Err(error.to_string())}Ok(())
}
pub(crate) fn load_encrypted<T:for<'de> Deserialize<'de>>(name:&str)->Result<Option<T>,String> { let path=config_path(name)?; if !path.exists(){return Ok(None)} let encrypted=std::fs::read(path).map_err(|e|e.to_string())?; let data=crypt(&encrypted,false)?; serde_json::from_slice(&data).map(Some).map_err(|e|e.to_string()) }
#[tauri::command] pub fn load_settings()->Result<SftpSettings,String> { Ok(load_encrypted("settings.bin")?.unwrap_or_else(||SftpSettings{port:22,editor_enabled:true,recording_fps:30,recording_quality:70,recording_audio:true,..Default::default()})) }
#[tauri::command] pub fn save_settings(settings:SftpSettings)->Result<(),String> { settings.upload.validate()?;save_encrypted("settings.bin",&settings) }
pub(crate) fn make_name(settings:&FilenameSettings,extension:&str)->Result<String,String> {
 if settings.pattern.is_empty() || settings.pattern.len()>32 { return Err("Filename pattern must contain 1 to 32 characters.".into()) }
 let mut name=String::with_capacity(settings.pattern.len()+4);
 for token in settings.pattern.bytes() {
  let alphabet:&[u8]=match token { b'L'=>b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz", b'A'=>b"ABCDEFGHIJKLMNOPQRSTUVWXYZ", b'a'=>b"abcdefghijklmnopqrstuvwxyz", b'9'=>b"0123456789", b'*'=>b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789", _=>return Err("Filename pattern may only contain L, A, a, 9, and *.".into()) };
  let limit=256-(256%alphabet.len()); loop { let mut byte=0u8; if unsafe{BCryptGenRandom(ptr::null_mut(),&mut byte,1,2)}!=0 { return Err("Could not generate a random filename".into()) } if (byte as usize)<limit {name.push(alphabet[byte as usize%alphabet.len()] as char);break} }
 }
 name.push('.'); name.push_str(extension); Ok(name)
}
#[tauri::command]
pub async fn choose_private_key()->Result<Option<String>,String>{tauri::async_runtime::spawn_blocking(||std::thread::spawn(||unsafe{
 let mut file=vec![0u16;32768];let filter:Vec<u16>="All files\0*.*\0\0".encode_utf16().collect();let title:Vec<u16>="Choose an SSH private key\0".encode_utf16().collect();let mut ofn:crate::OpenFileName=std::mem::zeroed();ofn.size=std::mem::size_of::<crate::OpenFileName>() as u32;ofn.filter=filter.as_ptr();ofn.filter_index=1;ofn.file=file.as_mut_ptr();ofn.max_file=file.len() as u32;ofn.title=title.as_ptr();ofn.flags=0x00001000|0x00000800|0x00000008|0x00080000;
 if crate::GetOpenFileNameW(&mut ofn)==0 {let error=crate::CommDlgExtendedError();return if error==0 {Ok(None)}else{Err(format!("Key picker failed: {error}"))}}let end=file.iter().position(|&c|c==0).unwrap_or(file.len());Ok(Some(String::from_utf16_lossy(&file[..end])))
}).join().map_err(|_|"Key picker failed")?).await.map_err(|e|e.to_string())?}
pub(crate) fn connect(settings:&SftpSettings)->Result<Session,String> { let addr=(settings.host.as_str(),settings.port).to_socket_addrs().map_err(|e|format!("Could not resolve host: {e}"))?.next().ok_or("Host has no address")?; let tcp=TcpStream::connect_timeout(&addr,Duration::from_secs(12)).map_err(|e|format!("Could not connect: {e}"))?; tcp.set_read_timeout(Some(Duration::from_secs(20))).ok(); tcp.set_write_timeout(Some(Duration::from_secs(20))).ok(); let mut session=Session::new().map_err(|e|e.to_string())?; session.set_tcp_stream(tcp); session.set_timeout(20000); session.handshake().map_err(|e|format!("SSH handshake failed: {e}"))?;
 let fingerprint=STANDARD.encode(session.host_key_hash(HashType::Sha256).ok_or("Server did not provide a host key")?); let id=format!("{}:{}",settings.host.to_lowercase(),settings.port); let mut known:std::collections::BTreeMap<String,String>=load_encrypted("hostkeys.bin")?.unwrap_or_default(); if let Some(expected)=known.get(&id) {if expected!=&fingerprint{return Err("The server's SSH host key has changed. Connection refused.".into())}} else {known.insert(id,fingerprint); save_encrypted("hostkeys.bin",&known)?;}
 if !settings.key.trim().is_empty(){session.userauth_pubkey_file(&settings.username,None,Path::new(&settings.key),if settings.passphrase.is_empty(){None}else{Some(&settings.passphrase)}).map_err(|e|format!("Private-key authentication failed: {e}"))?} else {session.userauth_password(&settings.username,&settings.password).map_err(|e|format!("Password authentication failed: {e}"))?} if !session.authenticated(){return Err("SFTP authentication failed.".into())} Ok(session)
}
struct RemoteOpenError{exists:bool,message:String}
enum RemoteSftp{Password(ssh2::Sftp),OpenSsh(crate::openssh::OpenSftp)}
enum RemoteFile<'a>{Password(ssh2::File),OpenSsh(crate::openssh::RemoteWriter<'a>)}
impl Write for RemoteFile<'_>{fn write(&mut self,buf:&[u8])->std::io::Result<usize>{match self{Self::Password(f)=>f.write(buf),Self::OpenSsh(f)=>f.write(buf)}}fn flush(&mut self)->std::io::Result<()>{match self{Self::Password(f)=>f.flush(),Self::OpenSsh(f)=>f.flush()}}}
impl RemoteFile<'_>{fn close(&mut self)->std::io::Result<()>{match self{Self::Password(f)=>f.close().map_err(std::io::Error::other),Self::OpenSsh(f)=>f.close()}}}
impl RemoteSftp{
 fn connect(settings:&SftpSettings)->Result<Self,String>{if !settings.key.trim().is_empty()||settings.password.is_empty(){crate::openssh::OpenSftp::connect(settings).map(Self::OpenSsh)}else{let session=connect(settings)?;session.sftp().map(Self::Password).map_err(|e|format!("SFTP setup failed: {e}"))}}
 fn open<'a>(&'a mut self,path:&str)->Result<RemoteFile<'a>,RemoteOpenError>{match self{Self::Password(sftp)=>sftp.open_mode(Path::new(path),OpenFlags::WRITE|OpenFlags::CREATE|OpenFlags::EXCLUSIVE,0o644,OpenType::File).map(RemoteFile::Password).map_err(|e|{let exists=e.code()==ssh2::ErrorCode::SFTP(11)||(e.code()==ssh2::ErrorCode::SFTP(4)&&sftp.stat(Path::new(path)).is_ok());RemoteOpenError{exists,message:e.to_string()}}),Self::OpenSsh(sftp)=>{let handle=sftp.open(path).map_err(|e|RemoteOpenError{exists:e.exists,message:e.message})?;Ok(RemoteFile::OpenSsh(sftp.writer(handle)))}}}
 fn remove(&mut self,path:&str)->Result<(),String>{match self{Self::Password(sftp)=>sftp.unlink(Path::new(path)).map_err(|e|e.to_string()),Self::OpenSsh(sftp)=>sftp.remove(path).map_err(|e|e.to_string())}}
 fn replace(&mut self,settings:&SftpSettings,source:&str,destination:&str)->Result<(),String>{match self{Self::Password(_)=>crate::openssh::replace_with_password(settings,source,destination),Self::OpenSsh(sftp)=>sftp.replace(source,destination).map_err(|e|e.to_string())}}
}
pub(crate) fn delete_remote_file(settings:&SftpSettings,name:&str)->Result<(),String>{if name.is_empty()||name=="."||name==".."||name.contains(['/','\\'])||settings.directory.trim().is_empty(){return Err("Invalid remote file path".into())}let path=format!("{}/{}",settings.directory.trim_end_matches('/'),name);RemoteSftp::connect(settings)?.remove(&path).map_err(|e|format!("Could not delete remote file: {e}"))}
#[derive(Clone,serde::Serialize,serde::Deserialize)]
pub(crate) enum UploadName { Random(String), Original(String) }
pub(crate) const UPLOAD_CANCELLED:&str="Upload cancelled.";
fn alternate_name(settings:&FilenameSettings,name:&str)->Result<String,String>{let extension=match name.rfind('.') {Some(i) if i>0&&i+1<name.len()=>&name[i+1..],_=>""};let mut generated=make_name(settings,extension)?;if extension.is_empty(){generated.pop();}Ok(generated)}
fn public_file_url(base:&str,name:&str)->Result<String,String>{let mut url=url::Url::parse(base).map_err(|_|"Invalid public URL")?;if !url.path().ends_with('/') {let path=format!("{}/",url.path());url.set_path(&path)}url.set_query(None);url.set_fragment(None);url.path_segments_mut().map_err(|_|"Invalid public URL")?.pop_if_empty().push(name);Ok(url.to_string())}
fn cancelled(flag:&Option<std::sync::Arc<std::sync::atomic::AtomicBool>>)->bool{flag.as_ref().is_some_and(|f|f.load(std::sync::atomic::Ordering::Acquire))}
struct ProgressWriter<W> {inner:W, progress:Option<crate::tray::UploadProgress>,cancelled:Option<std::sync::Arc<std::sync::atomic::AtomicBool>>}
impl<W:Write> Write for ProgressWriter<W> {fn write(&mut self,buf:&[u8])->std::io::Result<usize> {if cancelled(&self.cancelled){return Err(std::io::Error::other(UPLOAD_CANCELLED))}let written=self.inner.write(buf)?;if let Some(progress)=&mut self.progress {progress.advance(written);}Ok(written)}fn flush(&mut self)->std::io::Result<()> {if cancelled(&self.cancelled){return Err(std::io::Error::other(UPLOAD_CANCELLED))}self.inner.flush()}}
fn upload_buffer_size(size:Option<u64>,settings:&UploadSettings)->usize{if size.is_some_and(|n|n<u64::from(settings.cutoff_mib)*1024*1024){settings.small_buffer_bytes as usize}else{settings.large_buffer_bytes as usize}}
fn copy_upload(input:&mut impl Read,output:&mut impl Write,buffer_size:usize)->std::io::Result<u64>{let mut buffer=vec![0u8;buffer_size];let mut total=0u64;loop{let read=match input.read(&mut buffer){Ok(0)=>break,Ok(n)=>n,Err(e) if e.kind()==std::io::ErrorKind::Interrupted=>continue,Err(e)=>return Err(e)};output.write_all(&buffer[..read])?;total+=read as u64;}output.flush()?;Ok(total)}
#[cfg(test)] pub(crate) fn upload_data(settings:SftpSettings, input:impl Read+Seek, naming:UploadName, test:bool)->Result<String,String> {upload_data_with_progress(settings,input,naming,test,None)}
pub(crate) fn upload_data_with_progress(settings:SftpSettings, input:impl Read+Seek, naming:UploadName, test:bool, progress:Option<(tauri::AppHandle,u64)>)->Result<String,String> {
 if let Some((app,total))=progress {if !test {return crate::upload_queue::start(app,settings,input,naming,total)}}
 run_upload(settings,input,naming,test,None,None)
}
struct AttemptError {message:String,retryable:bool}
impl AttemptError {fn retry(message:impl Into<String>)->Self{Self{message:message.into(),retryable:true}} fn terminal(message:impl Into<String>)->Self{Self{message:message.into(),retryable:false}}}
pub(crate) fn run_upload(settings:SftpSettings,mut input:impl Read+Seek,naming:UploadName,test:bool,progress_app:Option<(tauri::AppHandle,u64)>,queue_id:Option<String>)->Result<String,String> {
 if settings.host.trim().is_empty()||settings.username.trim().is_empty()||settings.port==0||settings.directory.trim().is_empty(){return Err("Enter the SFTP host, port, username, and remote directory.".into())}
 settings.upload.validate()?;
 if !test { let u=url::Url::parse(&settings.url).map_err(|_|"Enter a valid public URL, including https://.")?;if u.scheme()!="https"&&u.scheme()!="http"{return Err("Public URL must start with http:// or https://.".into())} }
 let fixed_name=match &naming {UploadName::Original(name)=>{if name.is_empty()||name=="."||name==".."||name.contains(['/', '\\']){return Err("The copied file has an invalid filename.".into())}Some(name.clone())},_=>None};
 let can_ask=progress_app.is_some();let mut use_alternate=false;let mut replace_target:Option<String>=None;
 let upload_size=progress_app.as_ref().map(|(_,total)|*total).or(if test{Some(0)}else{None});let history_app=progress_app.as_ref().map(|(app,_)|app.clone());let mut progress=progress_app.map(|(app,total)|crate::tray::UploadProgress::new(app,total,queue_id.clone()));let flag=progress.as_ref().map(|p|p.cancellation_flag());
 let max_retries=if test{0}else{settings.upload.max_retries};
 let mut attempt=0;
 let (name,written)=loop {
  if cancelled(&flag){return Err(UPLOAD_CANCELLED.into())}
  if let Some(p)=progress.as_mut(){p.begin_attempt(attempt,max_retries);}
  input.seek(SeekFrom::Start(0)).map_err(|e|format!("Could not restart upload data: {e}"))?;
  let outcome=(||->Result<(String,u64),AttemptError>{
   let mut sftp=RemoteSftp::connect(&settings).map_err(AttemptError::retry)?;if cancelled(&flag){return Err(AttemptError::terminal(UPLOAD_CANCELLED))}
   for _ in 0..10000 {
    if cancelled(&flag){return Err(AttemptError::terminal(UPLOAD_CANCELLED))}
    let name=if replace_target.is_some(){format!(".serashot-{}",make_name(&FilenameSettings{pattern:"************".into()},"tmp").map_err(AttemptError::terminal)?)}else{match &fixed_name {Some(name) if use_alternate=>alternate_name(&settings.filename,name).map_err(AttemptError::terminal)?,Some(name)=>name.clone(),None=>match &naming{UploadName::Random(ext)=>make_name(&settings.filename,ext).map_err(AttemptError::terminal)?,_=>unreachable!()}}};
    let path=format!("{}/{}",settings.directory.trim_end_matches('/'),name);
    match sftp.open(&path) {
     Ok(file)=>{
      let mut writer=ProgressWriter{inner:file,progress:progress.take(),cancelled:flag.clone()};let copied=copy_upload(&mut input,&mut writer,upload_buffer_size(upload_size,&settings.upload));let closed=writer.inner.close();progress=writer.progress.take();drop(writer);let was_cancelled=cancelled(&flag);
      let written=match(copied,closed,was_cancelled){(Ok(n),Ok(()),false)=>n,(copy,close,cancelled_now)=>{
       if let Err(e)=sftp.remove(&path){return Err(AttemptError::terminal(format!("Upload {} but the partial server file {path} could not be removed: {e}",if cancelled_now{"was cancelled"}else{"failed"})))}
       if cancelled_now{return Err(AttemptError::terminal(UPLOAD_CANCELLED))}
       return Err(AttemptError::retry(format!("Upload failed: {}",copy.err().or_else(||close.err()).unwrap_or_else(||std::io::Error::other("Unknown error")))))
      }};
      if test{sftp.remove(&path).map_err(|e|AttemptError::terminal(format!("Upload succeeded, but test file cleanup failed: {e}")))?;return Ok((name,written))}
      if let Some(target)=replace_target.as_ref(){if let Err(error)=sftp.replace(&settings,&path,target){let cleanup=sftp.remove(&path);return Err(AttemptError::terminal(match cleanup{Ok(())=>format!("Could not confirm file replacement; check the server: {error}"),Err(cleanup)=>format!("Could not confirm file replacement; check the server. Temporary file {path} could not be removed: {cleanup}. Replacement error: {error}")}))}return Ok((fixed_name.as_ref().unwrap().clone(),written))}
      return Ok((name,written))
     }
     Err(e) if e.exists&&(fixed_name.is_none()||replace_target.is_some())=>continue,
     Err(e) if e.exists&&use_alternate=>continue,
     Err(e) if e.exists=>{if !can_ask{return Err(AttemptError::terminal(format!("Could not create remote file (it may already exist): {}",e.message)))}let app=history_app.as_ref().unwrap();let original=fixed_name.as_ref().unwrap();let url=public_file_url(&settings.url,original).map_err(AttemptError::terminal)?;match crate::conflict::ask(app,original,&url,flag.as_deref()).map_err(AttemptError::terminal)?{crate::conflict::Choice::Overwrite=>replace_target=Some(path),crate::conflict::Choice::Rename=>use_alternate=true,crate::conflict::Choice::Cancel=>return Err(AttemptError::terminal(UPLOAD_CANCELLED))}continue},
     Err(e)=>return Err(AttemptError::retry(format!("Could not create remote file: {}",e.message))),
    }
   }
   Err(AttemptError::terminal("Could not choose an unused filename"))
  })();
  match outcome {Ok(value)=>break value,Err(error)=>{
   if !error.retryable{return Err(error.message)}if cancelled(&flag){return Err(UPLOAD_CANCELLED.into())}if attempt>=max_retries{return Err(error.message)}
   attempt+=1;if let Some(p)=progress.as_mut(){p.retrying(attempt,max_retries,&error.message);}
   for _ in 0..10 {if cancelled(&flag){return Err(UPLOAD_CANCELLED.into())}std::thread::sleep(Duration::from_millis(100));}
  }}
 };
 if let Some(p)=progress.as_ref(){let _=p.finish();}
 if test{return Ok("Upload succeeded; the temporary test file was removed.".into())}
 let link=public_file_url(&settings.url,&name)?;if let Some(app)=history_app{if let Err(error)=crate::history::record(&app,name,link.clone(),written,&settings){use tauri::Emitter;let _=app.emit("upload-history-error",format!("Upload succeeded, but history could not be saved: {error}"));}}Ok(link)
}

#[cfg(test)] fn upload(settings:SftpSettings,bytes:Vec<u8>,test:bool)->Result<String,String> {upload_data(settings,Cursor::new(bytes),UploadName::Random("png".into()),test)}
#[tauri::command] pub async fn upload_image(app:tauri::AppHandle,settings:SftpSettings,data:String,test:bool)->Result<String,String> { let feedback=settings.clone(); let upload_app=app.clone();let result=tauri::async_runtime::spawn_blocking(move || { let bytes=if test { STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aL9sAAAAASUVORK5CYII=").unwrap() } else { STANDARD.decode(&data).map_err(|e|e.to_string())? };let length=bytes.len() as u64;let thumbnail=if settings.notification_popup&&settings.notification_thumbnail&&!test {Some(data)}else{None};let upload=upload_data_with_progress(settings,Cursor::new(bytes),UploadName::Random("png".into()),test,if test {None}else{Some((upload_app,length))});Ok::<_,String>((upload,length,thumbnail)) }).await.unwrap_or_else(|e|Err(e.to_string()));let (result,size,thumbnail)=match result{Ok((upload,size,thumbnail))=>(upload,Some(size),thumbnail),Err(error)=>(Err(error),None,None)};if !matches!(&result,Err(error) if error==UPLOAD_CANCELLED){crate::notifications::notify(app,&feedback,result.is_ok(),size,if result.is_ok(){thumbnail}else{None});}result }
// Persist the screenshot before releasing the capture window; the transfer then
// continues independently so other captures can be started immediately.
#[tauri::command] pub async fn enqueue_capture_upload(app:tauri::AppHandle,settings:SftpSettings,data:String)->Result<(),String>{
 let feedback=settings.clone();let prep_app=app.clone();let prep_settings=settings.clone();
 let prepared=tauri::async_runtime::spawn_blocking(move||{
  let bytes=STANDARD.decode(&data).map_err(|e|format!("Could not decode screenshot: {e}"))?;let size=bytes.len() as u64;
  let thumbnail=if prep_settings.notification_popup&&prep_settings.notification_thumbnail{Some(data)}else{None};
  let job=crate::upload_queue::prepare(&prep_app,&prep_settings,Cursor::new(bytes),UploadName::Random("png".into()),size)?;Ok::<_,String>((job,size,thumbnail))
 }).await.unwrap_or_else(|e|Err(format!("Could not queue screenshot: {e}")));
 let (job,size,thumbnail)=match prepared {Ok(value)=>value,Err(error)=>{if error!=UPLOAD_CANCELLED{crate::notifications::notify(app,&feedback,false,None,None);}return Err(error)}};
 tauri::async_runtime::spawn(async move {
  let worker_app=app.clone();let outcome=tauri::async_runtime::spawn_blocking(move||crate::upload_queue::run_prepared(worker_app,settings,job)).await.unwrap_or_else(|e|Err(format!("Could not upload screenshot: {e}")));
  if !matches!(&outcome,Err(error) if error==UPLOAD_CANCELLED){crate::notifications::notify(app.clone(),&feedback,outcome.is_ok(),Some(size),if outcome.is_ok(){thumbnail}else{None});}
  match outcome {Ok(link)=>{if let Err(error)=crate::copy_text(link.clone()){crate::selection::show_capture_error(format!("Upload succeeded, but the link could not be copied: {link} ({error})")).await;}},Err(error) if error!=UPLOAD_CANCELLED&&!feedback.notification_popup=>{crate::selection::show_capture_error(error).await;},_=>{}}
 });
 Ok(())
}
#[cfg(test)] mod tests {
 #[test] fn alternate_file_names_use_the_configured_pattern_and_keep_extensions(){let settings=super::FilenameSettings{pattern:"A9a9".into()};for (original,extension) in [("photo.PNG",Some("PNG")),("archive.tar.gz",Some("gz")),("README",None),(".env",None)]{let name=super::alternate_name(&settings,original).unwrap();let stem=if let Some(extension)=extension{name.strip_suffix(&format!(".{extension}")).unwrap()}else{name.as_str()};let bytes=stem.as_bytes();assert_eq!(bytes.len(),4);assert!(bytes[0].is_ascii_uppercase());assert!(bytes[1].is_ascii_digit());assert!(bytes[2].is_ascii_lowercase());assert!(bytes[3].is_ascii_digit());}}
 #[test] fn conflict_url_matches_upload_url_and_encodes_filename(){assert_eq!(super::public_file_url("https://example.test/uploads?old=1#fragment","a #é.png").unwrap(),"https://example.test/uploads/a%20%23%C3%A9.png");}
 use super::*;
 #[test] fn automatic_retries_reconnect_the_configured_number_of_times(){
  use std::sync::{Arc,atomic::{AtomicUsize,Ordering}};
  let listener=std::net::TcpListener::bind(("127.0.0.1",0)).unwrap();listener.set_nonblocking(true).unwrap();let port=listener.local_addr().unwrap().port();let count=Arc::new(AtomicUsize::new(0));let counter=count.clone();
  let server=std::thread::spawn(move||{let deadline=std::time::Instant::now()+Duration::from_secs(8);while std::time::Instant::now()<deadline&&counter.load(Ordering::Acquire)<3{match listener.accept(){Ok((socket,_))=>{counter.fetch_add(1,Ordering::AcqRel);drop(socket)},Err(e) if e.kind()==std::io::ErrorKind::WouldBlock=>std::thread::sleep(Duration::from_millis(10)),Err(e)=>panic!("{e}")}}});
  let settings=SftpSettings{host:"127.0.0.1".into(),port,username:"test".into(),password:"test".into(),directory:"/test".into(),url:"https://example.invalid/".into(),upload:UploadSettings{max_retries:2,..Default::default()},..Default::default()};
  let result=run_upload(settings,Cursor::new(b"fixture".to_vec()),UploadName::Random("txt".into()),false,None,None);server.join().unwrap();assert!(result.is_err());assert_eq!(count.load(Ordering::Acquire),3);
 }

 #[test] fn cancellation_stops_streaming_and_flush(){
  use std::sync::{Arc,atomic::{AtomicBool,Ordering}};
  struct CancelAfterWrite{flag:Arc<AtomicBool>,written:usize}
  impl Write for CancelAfterWrite{fn write(&mut self,buf:&[u8])->std::io::Result<usize>{self.written+=buf.len();self.flag.store(true,Ordering::Release);Ok(buf.len())}fn flush(&mut self)->std::io::Result<()>{Ok(())}}
  struct TestReader(std::io::Cursor<Vec<u8>>);impl Read for TestReader{fn read(&mut self,buf:&mut[u8])->std::io::Result<usize>{self.0.read(buf)}}
  let flag=Arc::new(AtomicBool::new(false));let mut writer=ProgressWriter{inner:CancelAfterWrite{flag:flag.clone(),written:0},progress:None,cancelled:Some(flag)};let size=512*1024;let error=copy_upload(&mut TestReader(std::io::Cursor::new(vec![0u8;size])),&mut writer,upload_buffer_size(Some(size as u64),&UploadSettings::default())).unwrap_err();assert_eq!(error.to_string(),UPLOAD_CANCELLED);assert!(writer.inner.written<size);assert_eq!(writer.flush().unwrap_err().to_string(),UPLOAD_CANCELLED);
 }
 #[test] fn upload_uses_size_based_buffers_and_handles_short_writes(){
  struct Probe{data:Vec<u8>,largest:usize}impl Write for Probe{fn write(&mut self,buf:&[u8])->std::io::Result<usize>{self.largest=self.largest.max(buf.len());let count=buf.len().min(16*1024);self.data.extend_from_slice(&buf[..count]);Ok(count)}fn flush(&mut self)->std::io::Result<()>{Ok(())}}
  for(size,expected) in [(100_000,32*1024),(3_000_000,256*1024)]{let data:Vec<u8>=(0..size).map(|i|(i%251) as u8).collect();let mut probe=Probe{data:Vec::new(),largest:0};let copied=copy_upload(&mut data.as_slice(),&mut probe,upload_buffer_size(Some(data.len() as u64),&UploadSettings::default())).unwrap();assert_eq!(copied,data.len() as u64);assert_eq!(probe.largest,expected);assert_eq!(probe.data,data);}
 }
 #[test] fn upload_buffer_defaults_customization_and_validation(){let defaults: SftpSettings=serde_json::from_str("{}").unwrap();let d=defaults.upload;assert_eq!(d.max_retries,0);assert_eq!(upload_buffer_size(Some(2*1024*1024-1),&d),32*1024);assert_eq!(upload_buffer_size(Some(2*1024*1024),&d),256*1024);assert_eq!(upload_buffer_size(None,&d),256*1024);let custom=UploadSettings{small_buffer_bytes:30_000,large_buffer_bytes:240_000,cutoff_mib:4,max_retries:0};assert!(custom.validate().is_ok());assert_eq!(upload_buffer_size(Some(3*1024*1024),&custom),30_000);assert_eq!(upload_buffer_size(Some(4*1024*1024),&custom),240_000);let decoded:UploadSettings=serde_json::from_str(&serde_json::to_string(&custom).unwrap()).unwrap();assert_eq!(decoded.large_buffer_bytes,240_000);assert!(UploadSettings{max_retries:21,..custom.clone()}.validate().is_err());assert!(UploadSettings{small_buffer_bytes:0,..custom.clone()}.validate().is_err());assert!(UploadSettings{cutoff_mib:0,..custom}.validate().is_err());}
 #[test] fn atomic_encrypted_history_round_trip_and_replace() {
  let path=std::env::temp_dir().join(format!("serashot-history-test-{}.bin",std::process::id()));
  let first=vec![crate::history::UploadEntry{name:"a1.png".into(),url:"https://example.test/a1.png".into(),size:123,uploaded_at:123456,destination:None}];
  save_encrypted_atomic_to_path(&path,&first).unwrap();let bytes=std::fs::read(&path).unwrap();assert!(!String::from_utf8_lossy(&bytes).contains("a1.png"));
  let decoded:Vec<crate::history::UploadEntry>=serde_json::from_slice(&crypt(&bytes,false).unwrap()).unwrap();assert_eq!(decoded[0].name,"a1.png");assert_eq!(decoded[0].size,123);
  save_encrypted_atomic_to_path(&path,&Vec::<crate::history::UploadEntry>::new()).unwrap();let decoded:Vec<crate::history::UploadEntry>=serde_json::from_slice(&crypt(&std::fs::read(&path).unwrap(),false).unwrap()).unwrap();assert!(decoded.is_empty());std::fs::remove_file(path).unwrap();
 }
 #[test] fn default_filename_is_letter_digit_letter_digit() {
  for _ in 0..100 { let name=make_name(&FilenameSettings::default(),"png").unwrap(); assert_eq!(name.len(),8); let b=name.as_bytes(); assert!(b[0].is_ascii_alphabetic() && b[1].is_ascii_digit() && b[2].is_ascii_alphabetic() && b[3].is_ascii_digit()); assert!(name.ends_with(".png")); }
 }
 #[test] fn custom_pattern_and_invalid_input() {
  for _ in 0..100 { let name=make_name(&FilenameSettings{pattern:"Aa9*".into()},"png").unwrap();let b=name.as_bytes();assert!(b[0].is_ascii_uppercase() && b[1].is_ascii_lowercase() && b[2].is_ascii_digit() && b[3].is_ascii_alphanumeric()); }
  assert!(make_name(&FilenameSettings{pattern:"".into()},"png").is_err());assert!(make_name(&FilenameSettings{pattern:"?".into()},"png").is_err());assert!(make_name(&FilenameSettings{pattern:"L".repeat(33)},"png").is_err());
 }
 #[test] fn old_settings_get_default_filename_pattern() {let settings:SftpSettings=serde_json::from_str("{}").unwrap();assert_eq!(settings.filename.pattern,"L9L9");assert!(settings.editor_enabled);assert!(!settings.video_editor_enabled);assert!(settings.region_hotkey.is_empty());assert!(settings.full_hotkey.is_empty());assert!(settings.video_hotkey.is_empty());assert!(!settings.notification_thumbnail);assert!(!settings.history_thumbnails);assert!(!settings.history_grid);}
 #[test] fn square_history_setting_round_trips(){let settings:SftpSettings=serde_json::from_str(r#"{"historyGrid":true,"historyThumbnails":false}"#).unwrap();assert!(settings.history_grid);assert!(!settings.history_thumbnails);let value=serde_json::to_value(settings).unwrap();assert_eq!(value["historyGrid"],true);assert_eq!(value["historyThumbnails"],false);}
 #[test] #[ignore] fn test_imported_sftp_upload() {
  let source=std::fs::read_to_string("../sx.json").expect("could not read the supplied config");
  let j:serde_json::Value=serde_json::from_str(source.trim_start_matches('\u{feff}')).expect("config JSON invalid");
  fn string(j:&serde_json::Value,k:&str)->String{j[k].as_str().unwrap_or("").to_string()}
  let s=SftpSettings{name:string(&j,"Name"),host:string(&j,"Host"),port:j["Port"].as_u64().unwrap_or(22) as u16,username:string(&j,"Username"),password:string(&j,"Password"),directory:string(&j,"SubFolderPath"),url:String::new(),key:string(&j,"Keypath"),passphrase:string(&j,"Passphrase"),enabled:false,filename:Default::default(),editor_enabled:true,region_hotkey:String::new(),full_hotkey:String::new(),video_hotkey:String::new(),clipboard_hotkey:String::new(),notification_sound:false,notification_popup:false,notification_thumbnail:false,history_thumbnails:false,history_grid:false,..Default::default()};
  let bytes=STANDARD.decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+aL9sAAAAASUVORK5CYII=").unwrap();
  assert_eq!(upload(s.clone(),bytes.clone(),true).expect("SFTP upload test failed"),"Upload succeeded; the temporary test file was removed.");
  let mut upload_settings=s.clone(); upload_settings.url=format!("{}://{}",string(&j,"BrowserProtocol"),string(&j,"HttpHomePath"));
  let link=upload(upload_settings,bytes.clone(),false).expect("Image upload failed");
  let name=link.rsplit('/').next().expect("URL did not include a name");
  let expected=name.len()==8 && name.ends_with(".png") && name.bytes().take(4).enumerate().all(|(i,c)|if i%2==0 {c.is_ascii_alphabetic()} else {c.is_ascii_digit()});
  let fetched=std::process::Command::new("curl.exe").args(["--fail","--silent","--show-error","--max-time","15",&link]).output();
  let tcp=std::net::TcpStream::connect((s.host.as_str(),s.port)).expect("Cleanup connection failed"); let mut session=Session::new().unwrap(); session.set_tcp_stream(tcp); session.handshake().unwrap(); session.userauth_password(&s.username,&s.password).unwrap(); let remote=format!("{}/{}",s.directory.trim_end_matches('/'),name); session.sftp().unwrap().unlink(Path::new(&remote)).expect("Could not remove uploaded test image");
  assert!(expected,"Generated filename format was incorrect"); let result=fetched.expect("Could not check the public URL"); assert!(result.status.success(),"Public URL request failed"); assert_eq!(result.stdout,bytes,"Public URL did not return the uploaded image");
 }
}

