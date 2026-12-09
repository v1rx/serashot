use std::{collections::HashSet, io::{self,Read,Write}, os::windows::process::CommandExt, process::{Child,Command,Stdio}, sync::{Arc,Mutex}, thread};
use crate::sftp::SftpSettings;

const MAX_PACKET:usize=1024*1024;
const CHUNK:usize=32*1024;
const PIPELINE:usize=16;
const STATUS:u8=101;
const HANDLE:u8=102;
const ATTRS:u8=105;

fn put_u32(buf:&mut Vec<u8>,n:u32){buf.extend_from_slice(&n.to_be_bytes());}
fn put_u64(buf:&mut Vec<u8>,n:u64){buf.extend_from_slice(&n.to_be_bytes());}
fn put_string(buf:&mut Vec<u8>,data:&[u8])->io::Result<()>{let n=u32::try_from(data.len()).map_err(|_|io::Error::other("SFTP field too large"))?;put_u32(buf,n);buf.extend_from_slice(data);Ok(())}
fn read_u32(data:&[u8],at:usize)->io::Result<u32>{let bytes:[u8;4] = data.get(at..at+4).ok_or_else(||io::Error::other("Truncated SFTP response"))?.try_into().unwrap();Ok(u32::from_be_bytes(bytes))}
fn read_string(data:&[u8],at:usize)->io::Result<&[u8]>{let n=read_u32(data,at)? as usize;let start=at.checked_add(4).ok_or_else(||io::Error::other("Invalid SFTP response"))?;let end=start.checked_add(n).ok_or_else(||io::Error::other("Invalid SFTP response"))?;data.get(start..end).ok_or_else(||io::Error::other("Truncated SFTP response"))}
fn send_packet(out:&mut impl Write,kind:u8,body:&[u8])->io::Result<()>{let size=body.len().checked_add(1).ok_or_else(||io::Error::other("SFTP packet too large"))?;if size>MAX_PACKET{return Err(io::Error::other("SFTP packet too large"))}out.write_all(&(size as u32).to_be_bytes())?;out.write_all(&[kind])?;out.write_all(body)?;out.flush()}
fn receive_packet(input:&mut impl Read)->io::Result<(u8,Vec<u8>)>{let mut len=[0u8;4];input.read_exact(&mut len)?;let size=u32::from_be_bytes(len) as usize;if size==0||size>MAX_PACKET{return Err(io::Error::other("Invalid SFTP packet length"))}let mut data=vec![0;size];input.read_exact(&mut data)?;let kind=data[0];data.remove(0);Ok((kind,data))}
fn status(data:&[u8])->io::Result<(u32,String)>{let code=read_u32(data,4)?;let message=read_string(data,8).map(|v|String::from_utf8_lossy(v).into_owned()).unwrap_or_default();Ok((code,message))}
fn response_error(code:u32,message:&str)->io::Error{io::Error::other(if message.is_empty(){format!("SFTP error {code}")}else{format!("SFTP error {code}: {message}")})}

pub struct OpenSftp {child:Option<Child>,input:Box<dyn Write+Send>,output:Box<dyn Read+Send>,errors:Arc<Mutex<Vec<u8>>>,stderr_thread:Option<thread::JoinHandle<()>>,next_id:u32}
pub(crate) fn replace_with_password(settings:&SftpSettings,source:&str,destination:&str)->Result<(),String>{
 let ssh=crate::sftp::connect(settings)?;let mut channel=ssh.channel_session().map_err(|e|e.to_string())?;channel.subsystem("sftp").map_err(|e|e.to_string())?;
 let mut session=OpenSftp{child:None,input:Box::new(channel.clone()),output:Box::new(channel),errors:Arc::new(Mutex::new(Vec::new())),stderr_thread:None,next_id:1};
 send_packet(&mut session.input,1,&3u32.to_be_bytes()).map_err(|e|e.to_string())?;let(kind,data)=receive_packet(&mut session.output).map_err(|e|e.to_string())?;if kind!=2||read_u32(&data,0).map_err(|e|e.to_string())?!=3{return Err("Server does not support SFTP version 3".into())}session.replace(source,destination).map_err(|e|e.to_string())
}
impl OpenSftp {
 pub fn connect(settings:&SftpSettings)->Result<Self,String>{
  let host=settings.host.trim();if host.is_empty()||host.starts_with('-')||host.contains(['\r','\n','\0']){return Err("Enter a valid SFTP host.".into())}
  if settings.username.is_empty()||settings.username.contains(['\r','\n','\0']){return Err("Enter a valid SFTP username.".into())}
  let root=std::env::var_os("WINDIR").ok_or("Windows directory is unavailable")?;let exe=std::path::PathBuf::from(root).join("System32").join("OpenSSH").join("ssh.exe");
  let mut cmd=Command::new(exe);cmd.creation_flags(0x08000000).args(["-T","-s","-o","BatchMode=yes","-o","StrictHostKeyChecking=yes","-o","PreferredAuthentications=publickey","-o","ConnectTimeout=12","-o","ServerAliveInterval=10","-o","ServerAliveCountMax=2","-p",&settings.port.to_string(),"-l",&settings.username]);
  let key=settings.key.trim().trim_matches('"');if !key.is_empty(){if !std::path::Path::new(key).is_file(){return Err("SSH private key file was not found.".into())}if key.to_ascii_lowercase().ends_with(".ppk"){return Err("PuTTY .ppk keys are not supported by Windows OpenSSH. Export the key in OpenSSH format first.".into())}cmd.arg("-i").arg(key);}
  cmd.arg("--").arg(host).arg("sftp").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
  let mut child=cmd.spawn().map_err(|e|format!("Could not start Windows OpenSSH: {e}"))?;let input=child.stdin.take().ok_or("Could not open SSH input")?;let output=child.stdout.take().ok_or("Could not open SSH output")?;let mut stderr=child.stderr.take().ok_or("Could not open SSH error output")?;let errors=Arc::new(Mutex::new(Vec::new()));let sink=errors.clone();let stderr_thread=thread::spawn(move||{let mut buf=[0u8;2048];while let Ok(n)=stderr.read(&mut buf){if n==0{break}if let Ok(mut target)=sink.lock(){let remaining=16384usize.saturating_sub(target.len());target.extend_from_slice(&buf[..n.min(remaining)]);}}});
  let mut session=Self{child:Some(child),input:Box::new(input),output:Box::new(output),errors,stderr_thread:Some(stderr_thread),next_id:1};let setup=(||->io::Result<()>{send_packet(&mut session.input,1,&3u32.to_be_bytes())?;let (kind,data)=receive_packet(&mut session.output)?;if kind!=2||read_u32(&data,0)?!=3{return Err(io::Error::other("Server does not support SFTP version 3"))}Ok(())})();
  if let Err(error)=setup{return Err(session.diagnostic(&format!("Could not start SFTP: {error}")))}Ok(session)
 }
 fn diagnostic(&mut self,prefix:&str)->String{if let Some(child)=self.child.as_mut(){let _=child.kill();let _=child.wait();}if let Some(thread)=self.stderr_thread.take(){let _=thread.join();}let msg=self.errors.lock().map(|v|String::from_utf8_lossy(&v).trim().to_owned()).unwrap_or_default();if msg.is_empty(){format!("{prefix}. Check the server's known_hosts entry and ssh-agent.")}else{format!("{prefix}: {msg}")}}
 fn request(&mut self,kind:u8,body:&[u8])->io::Result<u32>{let id=self.next_id;self.next_id=self.next_id.wrapping_add(1);let mut packet=Vec::with_capacity(body.len()+4);put_u32(&mut packet,id);packet.extend_from_slice(body);send_packet(&mut self.input,kind,&packet)?;Ok(id)}
 fn response(&mut self)->io::Result<(u8,u32,Vec<u8>)>{let(kind,data)=receive_packet(&mut self.output)?;let id=read_u32(&data,0)?;Ok((kind,id,data))}
 fn request_response(&mut self,kind:u8,body:&[u8])->io::Result<(u8,Vec<u8>)>{let expected=self.request(kind,body)?;let(kind,id,data)=self.response()?;if id!=expected{return Err(io::Error::other("Unexpected SFTP response ID"))}Ok((kind,data))}
 pub fn open(&mut self,path:&str)->Result<Vec<u8>,OpenError>{let mut body=Vec::new();put_string(&mut body,path.as_bytes()).map_err(OpenError::io)?;put_u32(&mut body,2|8|32);put_u32(&mut body,4);put_u32(&mut body,0o644);let(kind,data)=self.request_response(3,&body).map_err(OpenError::io)?;if kind==HANDLE{return read_string(&data,4).map(|h|h.to_vec()).map_err(OpenError::io)}if kind!=STATUS{return Err(OpenError::io(io::Error::other("Unexpected SFTP open response")))}let(code,msg)=status(&data).map_err(OpenError::io)?;let exists=code==11||(code==4&&self.exists(path).unwrap_or(false));Err(OpenError{exists,message:response_error(code,&msg).to_string()})}
 fn exists(&mut self,path:&str)->io::Result<bool>{let mut body=Vec::new();put_string(&mut body,path.as_bytes())?;let(kind,data)=self.request_response(7,&body)?;if kind==ATTRS{return Ok(true)}if kind==STATUS{let(code,_)=status(&data)?;if code==2{return Ok(false)}}Err(io::Error::other("Could not check remote file"))}
 pub fn remove(&mut self,path:&str)->io::Result<()>{let mut body=Vec::new();put_string(&mut body,path.as_bytes())?;self.status_request(13,&body)}
 pub fn replace(&mut self,source:&str,destination:&str)->io::Result<()>{let mut body=Vec::new();put_string(&mut body,b"posix-rename@openssh.com")?;put_string(&mut body,source.as_bytes())?;put_string(&mut body,destination.as_bytes())?;self.status_request(200,&body)}
 fn status_request(&mut self,kind:u8,body:&[u8])->io::Result<()>{let(kind,data)=self.request_response(kind,body)?;if kind!=STATUS{return Err(io::Error::other("Unexpected SFTP status response"))}let(code,msg)=status(&data)?;if code==0{Ok(())}else{Err(response_error(code,&msg))}}
 pub fn writer<'a>(&'a mut self,handle:Vec<u8>)->RemoteWriter<'a>{RemoteWriter{session:self,handle,offset:0,pending:HashSet::new(),closed:false}}
}
impl Drop for OpenSftp{fn drop(&mut self){if let Some(child)=self.child.as_mut(){let _=child.kill();let _=child.wait();}if let Some(thread)=self.stderr_thread.take(){let _=thread.join();}}}
pub struct OpenError {pub exists:bool,pub message:String}
impl OpenError{fn io(e:io::Error)->Self{Self{exists:false,message:e.to_string()}}}
pub struct RemoteWriter<'a>{session:&'a mut OpenSftp,handle:Vec<u8>,offset:u64,pending:HashSet<u32>,closed:bool}
impl RemoteWriter<'_>{
 fn receive_ack(&mut self)->io::Result<()>{let(kind,id,data)=self.session.response()?;if !self.pending.remove(&id){return Err(io::Error::other("Unexpected SFTP write response"))}if kind!=STATUS{return Err(io::Error::other("Unexpected SFTP write status"))}let(code,msg)=status(&data)?;if code==0{Ok(())}else{Err(response_error(code,&msg))}}
 pub fn close(&mut self)->io::Result<()>{if self.closed{return Ok(())}let flushed=self.flush();if !self.pending.is_empty(){return flushed}let mut body=Vec::new();put_string(&mut body,&self.handle)?;let closed=self.session.status_request(4,&body);self.closed=closed.is_ok();flushed.and(closed)}
}
impl Write for RemoteWriter<'_>{fn write(&mut self,buf:&[u8])->io::Result<usize>{if buf.is_empty(){return Ok(0)}if self.pending.len()>=PIPELINE{self.receive_ack()?}let n=buf.len().min(CHUNK);let mut body=Vec::with_capacity(n+self.handle.len()+20);put_string(&mut body,&self.handle)?;put_u64(&mut body,self.offset);put_string(&mut body,&buf[..n])?;let id=self.session.request(6,&body)?;self.pending.insert(id);self.offset=self.offset.checked_add(n as u64).ok_or_else(||io::Error::other("File is too large"))?;Ok(n)}fn flush(&mut self)->io::Result<()>{let mut first=None;while !self.pending.is_empty(){let before=self.pending.len();if let Err(e)=self.receive_ack(){if first.is_none(){first=Some(e)}if self.pending.len()==before{break}}}match first{Some(e)=>Err(e),None=>Ok(())}}}

#[cfg(test)]
mod tests {
 use super::*;
 #[test]
 fn sftp_packets_round_trip_and_reject_invalid_lengths(){
  let mut frame=Vec::new();let mut body=Vec::new();put_u32(&mut body,42);put_string(&mut body,b"hello").unwrap();send_packet(&mut frame,3,&body).unwrap();let (kind,decoded)=receive_packet(&mut frame.as_slice()).unwrap();assert_eq!(kind,3);assert_eq!(read_u32(&decoded,0).unwrap(),42);assert_eq!(read_string(&decoded,4).unwrap(),b"hello");assert!(receive_packet(&mut &[0,0,0,0][..]).is_err());assert!(read_string(&[0,0,0,5,b'x'],0).is_err());
 }
 #[test]
 fn status_response_decodes_code_and_message(){let mut packet=Vec::new();put_u32(&mut packet,7);put_u32(&mut packet,4);put_string(&mut packet,b"Permission denied").unwrap();let(code,msg)=status(&packet).unwrap();assert_eq!(code,4);assert_eq!(msg,"Permission denied");}
 struct PipeRead{rx:std::sync::mpsc::Receiver<Vec<u8>>,buffer:std::io::Cursor<Vec<u8>>}
 impl Read for PipeRead{fn read(&mut self,out:&mut[u8])->io::Result<usize>{if out.is_empty(){return Ok(0)}loop{let n=self.buffer.read(out)?;if n>0{return Ok(n)}match self.rx.recv(){Ok(bytes)=>self.buffer=std::io::Cursor::new(bytes),Err(_)=>return Ok(0)}}}}
 struct PipeWrite(std::sync::mpsc::Sender<Vec<u8>>);
 impl Write for PipeWrite{fn write(&mut self,data:&[u8])->io::Result<usize>{self.0.send(data.to_vec()).map_err(|_|io::Error::other("pipe closed"))?;Ok(data.len())}fn flush(&mut self)->io::Result<()>{Ok(())}}
 #[test]
 fn detects_existing_file_and_requests_atomic_replace(){
  let(to_server,server_rx)=std::sync::mpsc::channel();let(to_client,client_rx)=std::sync::mpsc::channel();
  let server=thread::spawn(move||{let mut input=PipeRead{rx:server_rx,buffer:std::io::Cursor::new(Vec::new())};let mut output=PipeWrite(to_client);for expected in [3u8,7,200]{let(kind,data)=receive_packet(&mut input).unwrap();assert_eq!(kind,expected);let id=read_u32(&data,0).unwrap();let mut reply=Vec::new();put_u32(&mut reply,id);match kind{3=>{put_u32(&mut reply,4);put_string(&mut reply,b"Failure").unwrap();send_packet(&mut output,STATUS,&reply).unwrap()},7=>{put_u32(&mut reply,0);send_packet(&mut output,ATTRS,&reply).unwrap()},200=>{let extension=read_string(&data,4).unwrap();assert_eq!(extension,b"posix-rename@openssh.com");let source_at=8+extension.len();let source=read_string(&data,source_at).unwrap();assert_eq!(source,b"/uploads/.tmp");assert_eq!(read_string(&data,source_at+4+source.len()).unwrap(),b"/uploads/file.png");put_u32(&mut reply,0);put_string(&mut reply,b"").unwrap();send_packet(&mut output,STATUS,&reply).unwrap()},_=>unreachable!()}}});
  let mut session=OpenSftp{child:None,input:Box::new(PipeWrite(to_server)),output:Box::new(PipeRead{rx:client_rx,buffer:std::io::Cursor::new(Vec::new())}),errors:Arc::new(Mutex::new(Vec::new())),stderr_thread:None,next_id:1};let error=session.open("/uploads/file.png").err().expect("existing file must fail exclusive open");assert!(error.exists);session.replace("/uploads/.tmp","/uploads/file.png").unwrap();server.join().unwrap();
 }
 #[test]
 fn pipelined_upload_closes_and_removes_file(){
  let(to_server,server_rx)=std::sync::mpsc::channel();let(to_client,client_rx)=std::sync::mpsc::channel();let(finished_tx,finished_rx)=std::sync::mpsc::channel();
  let server=thread::spawn(move||{let mut input=PipeRead{rx:server_rx,buffer:std::io::Cursor::new(Vec::new())};let mut output=PipeWrite(to_client);let mut saved=Vec::new();let mut operations=Vec::new();loop{let(kind,data)=match receive_packet(&mut input){Ok(v)=>v,Err(_)=>break};let id=read_u32(&data,0).unwrap();operations.push(kind);let mut response=Vec::new();put_u32(&mut response,id);if kind==3{assert_eq!(read_string(&data,4).unwrap(),b"/uploads/file.bin");put_string(&mut response,b"handle").unwrap();send_packet(&mut output,HANDLE,&response).unwrap();continue}if kind==6{let handle=read_string(&data,4).unwrap();assert_eq!(handle,b"handle");let pos=8+handle.len();let offset=u64::from_be_bytes(data[pos..pos+8].try_into().unwrap());let chunk=read_string(&data,pos+8).unwrap();assert_eq!(offset as usize,saved.len());saved.extend_from_slice(chunk);}put_u32(&mut response,0);put_string(&mut response,b"").unwrap();put_string(&mut response,b"").unwrap();send_packet(&mut output,STATUS,&response).unwrap();if kind==13{break}}finished_tx.send((saved,operations)).unwrap();});
  let mut session=OpenSftp{child:None,input:Box::new(PipeWrite(to_server)),output:Box::new(PipeRead{rx:client_rx,buffer:std::io::Cursor::new(Vec::new())}),errors:Arc::new(Mutex::new(Vec::new())),stderr_thread:None,next_id:1};let handle=session.open("/uploads/file.bin").unwrap_or_else(|e|panic!("{}",e.message));let expected:Vec<u8>=(0..700_000).map(|n|(n%251) as u8).collect();{let mut writer=session.writer(handle);writer.write_all(&expected).unwrap();writer.close().unwrap();}session.remove("/uploads/file.bin").unwrap();let(saved,ops)=finished_rx.recv().unwrap();server.join().unwrap();assert_eq!(saved,expected);assert_eq!(ops.first(),Some(&3));assert!(ops.iter().filter(|&&op|op==6).count()>PIPELINE);assert_eq!(&ops[ops.len()-2..],&[4,13]);
 }
 #[test]
 fn rejects_missing_key_before_starting_ssh(){let settings=SftpSettings{host:"example.invalid".into(),username:"user".into(),port:22,key:"Z:\\serashot-nonexistent-key".into(),..Default::default()};let error=match OpenSftp::connect(&settings){Ok(_)=>panic!("missing key accepted"),Err(e)=>e};assert!(error.contains("private key file was not found"));}
}
