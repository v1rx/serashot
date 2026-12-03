use serde::{Deserialize,Serialize};
use std::sync::Mutex;
use tauri::Emitter;

static HISTORY_LOCK:Mutex<()>=Mutex::new(());

#[derive(Clone,Serialize,Deserialize)]
#[serde(rename_all="camelCase")]
pub struct UploadEntry { pub name:String, pub url:String, pub size:u64, pub uploaded_at:u64, #[serde(default,skip_serializing_if="Option::is_none")] pub destination:Option<Destination> }
#[derive(Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(rename_all="camelCase")]
pub struct Destination { host:String,port:u16,username:String,directory:String }
impl Destination {fn from_settings(s:&crate::sftp::SftpSettings)->Self{Self{host:s.host.to_lowercase(),port:s.port,username:s.username.clone(),directory:s.directory.trim_end_matches('/').to_string()}}}

#[tauri::command]
pub fn load_upload_history()->Result<Vec<UploadEntry>,String>{
 let _lock=HISTORY_LOCK.lock().map_err(|_|"Upload history is unavailable")?;
 let mut entries:Vec<UploadEntry>=crate::sftp::load_encrypted("history.bin")?.unwrap_or_default();
 entries.reverse();Ok(entries)
}

pub fn record(app:&tauri::AppHandle,name:String,url:String,size:u64,settings:&crate::sftp::SftpSettings)->Result<(),String>{
 let _lock=HISTORY_LOCK.lock().map_err(|_|"Upload history is unavailable")?;
 let mut entries:Vec<UploadEntry>=crate::sftp::load_encrypted("history.bin")?.unwrap_or_default();
 let uploaded_at=std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e|e.to_string())?.as_millis().try_into().map_err(|_|"Invalid upload time")?;
 entries.push(UploadEntry{name,url,size,uploaded_at,destination:Some(Destination::from_settings(settings))});
 crate::sftp::save_encrypted_atomic("history.bin",&entries)?;
 let _=app.emit("upload-history-changed",());Ok(())
}
fn find_entry(url:&str,uploaded_at:u64)->Result<UploadEntry,String>{load_upload_history()?.into_iter().find(|e|e.url==url&&e.uploaded_at==uploaded_at).ok_or_else(||"Upload is no longer in history".into())}
#[tauri::command]
pub fn remove_history_entry(app:tauri::AppHandle,url:String,uploaded_at:u64)->Result<(),String>{
 let _lock=HISTORY_LOCK.lock().map_err(|_|"Upload history is unavailable")?;let mut entries:Vec<UploadEntry>=crate::sftp::load_encrypted("history.bin")?.unwrap_or_default();let before=entries.len();entries.retain(|e|e.url!=url||e.uploaded_at!=uploaded_at);if before==entries.len(){return Err("Upload is no longer in history".into())}crate::sftp::save_encrypted_atomic("history.bin",&entries)?;let _=app.emit("upload-history-changed",());Ok(())
}
fn validate_destination(entry:&UploadEntry,settings:&crate::sftp::SftpSettings)->Result<(),String>{
 if entry.name.is_empty()||entry.name=="."||entry.name==".."||entry.name.contains(['/','\\']){return Err("Invalid filename".into())}
 if entry.destination.as_ref().is_some_and(|d|*d!=Destination::from_settings(settings)){return Err("This upload belongs to a different SFTP destination. Restore its original settings before deleting it.".into())}
 let mut base=url::Url::parse(&settings.url).map_err(|_|"Invalid public URL in SFTP settings")?;if !matches!(base.scheme(),"http"|"https"){return Err("Invalid public URL in SFTP settings".into())}if !base.path().ends_with('/') {let path=format!("{}/",base.path());base.set_path(&path);}base.set_query(None);base.set_fragment(None);base.path_segments_mut().map_err(|_|"Invalid public URL")?.pop_if_empty().push(&entry.name);if base.as_str()!=entry.url{return Err("This upload does not match the current SFTP public URL.".into())}Ok(())
}
#[tauri::command]
pub async fn delete_history_remote(app:tauri::AppHandle,url:String,uploaded_at:u64)->Result<(),String>{
 tauri::async_runtime::spawn_blocking(move||{let entry=find_entry(&url,uploaded_at)?;let settings=crate::sftp::load_settings()?;validate_destination(&entry,&settings)?;crate::sftp::delete_remote_file(&settings,&entry.name)?;remove_history_entry(app,url,uploaded_at).map_err(|e|format!("The server file was deleted, but history could not be updated: {e}"))}).await.map_err(|e|e.to_string())?
}
#[link(name="shell32")] extern "system" {fn ShellExecuteW(hwnd:*mut std::ffi::c_void,operation:*const u16,file:*const u16,parameters:*const u16,directory:*const u16,show:i32)->isize;}
fn open_browser(url:&str)->Result<(),String>{let wide:Vec<u16>=url.encode_utf16().chain(std::iter::once(0)).collect();let result=unsafe{ShellExecuteW(std::ptr::null_mut(),std::ptr::null(),wide.as_ptr(),std::ptr::null(),std::ptr::null(),1)};if result<=32{Err("Could not open the link".into())}else{Ok(())}}
#[tauri::command]
pub fn open_history_url(url:String,uploaded_at:u64)->Result<(),String>{let entry=find_entry(&url,uploaded_at)?;let parsed=url::Url::parse(&entry.url).map_err(|_|"Invalid upload URL")?;if !matches!(parsed.scheme(),"http"|"https"){return Err("Unsupported upload URL".into())}open_browser(&entry.url)}
#[tauri::command]
pub fn open_website()->Result<(),String>{open_browser("https://v1r.eu/")}
#[tauri::command]
pub fn open_five_sh()->Result<(),String>{open_browser("https://five.sh/")}

const MAX_TEXT_PREVIEW:usize=1024*1024;
async fn download_text(url:&str)->Result<String,String>{
 let parsed=url::Url::parse(url).map_err(|_|"Invalid upload URL")?;
 if !matches!(parsed.scheme(),"http"|"https"){return Err("Unsupported upload URL".into())}
 let client=reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).redirect(reqwest::redirect::Policy::limited(5)).build().map_err(|e|e.to_string())?;
 let mut response=client.get(parsed).send().await.map_err(|e|format!("Could not load file: {e}"))?.error_for_status().map_err(|e|format!("Could not load file: {e}"))?;
 if response.content_length().is_some_and(|len|len>MAX_TEXT_PREVIEW as u64){return Err("This text file is too large to preview.".into())}
 let mut bytes=Vec::new();while let Some(chunk)=response.chunk().await.map_err(|e|format!("Could not read file: {e}"))? {if bytes.len().saturating_add(chunk.len())>MAX_TEXT_PREVIEW{return Err("This text file is too large to preview.".into())}bytes.extend_from_slice(&chunk);}
 String::from_utf8(bytes).map(|s|s.trim_start_matches('\u{feff}').to_string()).map_err(|_|"This file is not UTF-8 text.".into())
}
#[tauri::command]
pub async fn preview_history_text(url:String)->Result<String,String>{
 if !load_upload_history()?.iter().any(|entry|entry.url==url){return Err("Upload is not in history".into())}
 download_text(&url).await
}

// Only metadata at the beginning of the file is needed; never download a whole album.
const MAX_COVER_METADATA:usize=8*1024*1024;
fn be32(bytes:&[u8])->Option<usize>{Some(u32::from_be_bytes(bytes.get(..4)?.try_into().ok()?) as usize)}
fn syncsafe(bytes:&[u8])->Option<usize>{let b=bytes.get(..4)?;if b.iter().any(|x|x&0x80!=0){return None}Some(((b[0] as usize)<<21)|((b[1] as usize)<<14)|((b[2] as usize)<<7)|b[3] as usize)}
fn image_data(bytes:&[u8])->Option<String>{
 use base64::Engine;
 let mime=if bytes.starts_with(b"\x89PNG\r\n\x1a\n"){"image/png"}else if bytes.starts_with(b"\xff\xd8\xff"){"image/jpeg"}else if bytes.starts_with(b"GIF8"){"image/gif"}else if bytes.starts_with(b"RIFF")&&bytes.get(8..12)==Some(b"WEBP"){"image/webp"}else{return None};
 Some(format!("data:{mime};base64,{}",base64::engine::general_purpose::STANDARD.encode(bytes)))
}
fn terminator(bytes:&[u8],wide:bool)->Option<usize>{if wide{bytes.chunks_exact(2).position(|c|c==[0,0]).map(|n|n*2+2)}else{bytes.iter().position(|&b|b==0).map(|n|n+1)}}
fn id3_picture(frame:&[u8],v2:bool)->Option<(u8,String)>{
 let encoding=*frame.first()?;let mut pos=1;
 if v2{pos+=3}else{pos+=terminator(frame.get(pos..)?,false)?;}
 let kind=*frame.get(pos)?;pos+=1;pos+=terminator(frame.get(pos..)?,encoding==1||encoding==2)?;
 Some((kind,image_data(frame.get(pos..)?)?))
}
fn flac_picture(block:&[u8])->Option<(u8,String)>{
 let kind=be32(block)? as u8;let mut p=4;let mime=be32(block.get(p..)?)?;p=p.checked_add(4+mime)?;let description=be32(block.get(p..)?)?;p=p.checked_add(4+description+16)?;let len=be32(block.get(p..)?)?;p+=4;Some((kind,image_data(block.get(p..p.checked_add(len)?)?)?))
}
pub(crate) fn embedded_cover(bytes:&[u8])->Option<String>{
 let mut fallback=None;
 if bytes.starts_with(b"fLaC") {
  let mut p=4;while p+4<=bytes.len(){let header=bytes[p];let len=((bytes[p+1] as usize)<<16)|((bytes[p+2] as usize)<<8)|bytes[p+3] as usize;p+=4;let block=bytes.get(p..p.checked_add(len)?)?;if header&127==6{if let Some((kind,img))=flac_picture(block){if kind==3{return Some(img)}if fallback.is_none(){fallback=Some(img)}}}p+=len;if header&128!=0{break}}
 } else if bytes.starts_with(b"ID3") {
  let version=*bytes.get(3)?;if !(2..=4).contains(&version){return None}let flags=*bytes.get(5)?;if flags&0x80!=0{return None}let end=(10+syncsafe(bytes.get(6..10)?)?).min(bytes.len());let mut p=10;
  if version>=3&&flags&0x40!=0 {let size=if version==4{syncsafe(bytes.get(p..p+4)?)?}else{be32(bytes.get(p..p+4)?)?.checked_add(4)?};p=p.checked_add(size)?;}
  let header=if version==2{6}else{10};while p+header<=end{let id=&bytes[p..p+if version==2{3}else{4}];if id.iter().all(|&b|b==0){break}let len=if version==2{((bytes[p+3] as usize)<<16)|((bytes[p+4] as usize)<<8)|bytes[p+5] as usize}else if version==4{syncsafe(&bytes[p+4..p+8])?}else{be32(&bytes[p+4..p+8])?};let frame_flags=if version==2{0}else{bytes[p+9]};p+=header;if p.checked_add(len)?>end{return fallback}let frame=bytes.get(p..p.checked_add(len)?)?;if (id==b"APIC"||id==b"PIC")&&frame_flags==0{if let Some((kind,img))=id3_picture(frame,version==2){if kind==3{return Some(img)}if fallback.is_none(){fallback=Some(img)}}}p+=len;}
 }
 fallback
}
fn metadata_complete(bytes:&[u8])->bool{
 if bytes.starts_with(b"ID3"){return bytes.len()>=10&&syncsafe(&bytes[6..10]).is_some_and(|size|bytes.len()>=10+size)}
 if bytes.starts_with(b"fLaC"){let mut p=4;while p+4<=bytes.len(){let header=bytes[p];let len=((bytes[p+1] as usize)<<16)|((bytes[p+2] as usize)<<8)|bytes[p+3] as usize;p+=4+len;if p>bytes.len(){return false}if header&128!=0{return true}}}
 false
}
#[tauri::command]
pub async fn preview_history_cover(url:String)->Result<Option<String>,String>{
 if !load_upload_history()?.iter().any(|entry|entry.url==url&&matches!(entry.name.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str(),"mp3"|"flac")){return Err("Audio upload is not in history".into())}
 let parsed=url::Url::parse(&url).map_err(|_|"Invalid upload URL")?;if !matches!(parsed.scheme(),"http"|"https"){return Err("Unsupported upload URL".into())}
 let client=reqwest::Client::builder().timeout(std::time::Duration::from_secs(15)).redirect(reqwest::redirect::Policy::limited(5)).build().map_err(|e|e.to_string())?;
 let mut response=client.get(parsed).header(reqwest::header::RANGE,format!("bytes=0-{}",MAX_COVER_METADATA-1)).send().await.map_err(|e|e.to_string())?.error_for_status().map_err(|e|e.to_string())?;
 let mut bytes=Vec::new();while bytes.len()<MAX_COVER_METADATA {let Some(chunk)=response.chunk().await.map_err(|e|e.to_string())? else{break};let count=chunk.len().min(MAX_COVER_METADATA-bytes.len());bytes.extend_from_slice(&chunk[..count]);if count<chunk.len()||metadata_complete(&bytes){break}}
 Ok(embedded_cover(&bytes))
}

#[cfg(test)] mod tests {
 use super::*;
 use std::io::{Read,Write};
 fn serve(response:Vec<u8>)->(String,std::thread::JoinHandle<()>) {let listener=std::net::TcpListener::bind("127.0.0.1:0").unwrap();let address=listener.local_addr().unwrap();let thread=std::thread::spawn(move||{let (mut stream,_)=listener.accept().unwrap();let mut request=[0u8;2048];let _=stream.read(&mut request);stream.write_all(&response).unwrap();});(format!("http://{address}/test.txt"),thread)}
 #[test] fn text_preview_loads_utf8_and_rejects_oversize(){
  let body="Hello, Serashot!";let (url,thread)=serve(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).into_bytes());assert_eq!(tauri::async_runtime::block_on(download_text(&url)).unwrap(),body);thread.join().unwrap();
  let (url,thread)=serve(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",MAX_TEXT_PREVIEW+1).into_bytes());assert!(tauri::async_runtime::block_on(download_text(&url)).unwrap_err().contains("too large"));thread.join().unwrap();
 }
 #[test] fn extracts_mp3_and_flac_cover_art(){
  let png=b"\x89PNG\r\n\x1a\nexample";
  let mut apic=b"\x00image/png\x00\x03\x00".to_vec();apic.extend_from_slice(png);
  let mut frames=b"APIC".to_vec();frames.extend_from_slice(&(apic.len() as u32).to_be_bytes());frames.extend_from_slice(&[0,0]);frames.extend_from_slice(&apic);
  let mut mp3=b"ID3\x03\x00\x00".to_vec();mp3.extend_from_slice(&[0,0,0,frames.len() as u8]);mp3.extend_from_slice(&frames);
  let expected=image_data(png);assert_eq!(embedded_cover(&mp3),expected);
  let mut picture=Vec::new();picture.extend_from_slice(&3u32.to_be_bytes());picture.extend_from_slice(&9u32.to_be_bytes());picture.extend_from_slice(b"image/png");picture.extend_from_slice(&0u32.to_be_bytes());picture.extend_from_slice(&[0;16]);picture.extend_from_slice(&(png.len() as u32).to_be_bytes());picture.extend_from_slice(png);
  let mut flac=b"fLaC".to_vec();flac.extend_from_slice(&[0x86,0,0,picture.len() as u8]);flac.extend_from_slice(&picture);assert_eq!(embedded_cover(&flac),expected);
  assert_eq!(embedded_cover(b"fLaC\x80\0\0\0"),None);assert_eq!(embedded_cover(&mp3[..15]),None);
 }
 #[test] fn deletion_requires_matching_history_destination_and_url(){
  let settings=crate::sftp::SftpSettings{host:"example.test".into(),port:22,username:"user".into(),directory:"/uploads".into(),url:"https://example.test/files/".into(),..Default::default()};
  let mut entry=UploadEntry{name:"file #1.png".into(),url:"https://example.test/files/file%20%231.png".into(),size:1,uploaded_at:1,destination:Some(Destination::from_settings(&settings))};
  assert!(validate_destination(&entry,&settings).is_ok());let mut changed=settings.clone();changed.directory="/other".into();assert!(validate_destination(&entry,&changed).is_err());entry.name="../other".into();assert!(validate_destination(&entry,&settings).is_err());entry.name="file #1.png".into();entry.destination=None;assert!(validate_destination(&entry,&settings).is_ok());entry.url="https://other.test/file.png".into();assert!(validate_destination(&entry,&settings).is_err());
 }
}
