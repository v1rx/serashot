use std::{collections::HashMap, sync::{Mutex, atomic::{AtomicBool,AtomicU64,Ordering}, mpsc}, time::Duration};
use tauri::{Manager,State,WebviewUrl,WebviewWindow,WebviewWindowBuilder,WindowEvent};

#[derive(Clone,Copy,Debug,PartialEq,Eq)]
pub enum Choice { Overwrite, Rename, Cancel }
struct Pending { name:String, url:String, reply:mpsc::Sender<Choice> }
#[derive(Default)]
pub struct ConflictState { pending:Mutex<HashMap<String,Pending>>, next:AtomicU64 }

fn resolve(state:&ConflictState,label:&str,choice:Choice)->Result<(),String>{
 let item=state.pending.lock().map_err(|_|"Conflict dialog is unavailable")?.remove(label);
 if let Some(item)=item {let _=item.reply.send(choice);}
 Ok(())
}

pub fn ask(app:&tauri::AppHandle,name:&str,url:&str,cancelled:Option<&AtomicBool>)->Result<Choice,String>{
 let state=app.state::<ConflictState>();let label=format!("upload-conflict-{}",state.next.fetch_add(1,Ordering::Relaxed));let(tx,rx)=mpsc::channel();
 state.pending.lock().map_err(|_|"Conflict dialog is unavailable")?.insert(label.clone(),Pending{name:name.into(),url:url.into(),reply:tx});
 let window=match WebviewWindowBuilder::new(app,&label,WebviewUrl::App("upload-conflict.html".into())).title("Serashot — file already exists").theme(Some(tauri::Theme::Dark)).inner_size(500.0,290.0).center().resizable(false).decorations(false).always_on_top(true).skip_taskbar(false).visible(false).build(){Ok(window)=>window,Err(error)=>{let _=resolve(&state,&label,Choice::Cancel);return Err(format!("Could not open conflict dialog: {error}"))}};
 let event_app=app.clone();let event_label=label.clone();window.on_window_event(move|event|if matches!(event,WindowEvent::Destroyed){let _=resolve(&event_app.state::<ConflictState>(),&event_label,Choice::Cancel);});
 loop{match rx.recv_timeout(Duration::from_millis(200)){Ok(choice)=>return Ok(choice),Err(mpsc::RecvTimeoutError::Disconnected)=>return Ok(Choice::Cancel),Err(mpsc::RecvTimeoutError::Timeout)=>{if cancelled.is_some_and(|flag|flag.load(Ordering::Acquire)){let _=resolve(&state,&label,Choice::Cancel);let _=window.close();return Ok(Choice::Cancel)}}}}
}

#[derive(serde::Serialize)] pub struct ConflictInfo {name:String,url:String}
#[tauri::command]
pub fn conflict_filename(window:WebviewWindow,state:State<'_,ConflictState>)->Result<ConflictInfo,String>{state.pending.lock().map_err(|_|"Conflict dialog is unavailable".to_string())?.get(window.label()).map(|item|ConflictInfo{name:item.name.clone(),url:item.url.clone()}).ok_or("Conflict dialog is no longer active".into())}
#[tauri::command]
pub fn resolve_conflict(window:WebviewWindow,state:State<'_,ConflictState>,choice:&str)->Result<(),String>{
 let choice=match choice{"overwrite"=>Choice::Overwrite,"rename"=>Choice::Rename,"cancel"=>Choice::Cancel,_=>return Err("Invalid conflict choice".into())};
 resolve(&state,window.label(),choice)?;let _=window.close();Ok(())
}

#[cfg(test)] mod tests {
 use super::*;
 #[test] fn decisions_are_routed_only_to_their_own_upload(){let state=ConflictState::default();let(first_tx,first_rx)=mpsc::channel();let(second_tx,second_rx)=mpsc::channel();{let mut pending=state.pending.lock().unwrap();pending.insert("first".into(),Pending{name:"one.png".into(),url:"https://example.test/one.png".into(),reply:first_tx});pending.insert("second".into(),Pending{name:"two.png".into(),url:"https://example.test/two.png".into(),reply:second_tx});}resolve(&state,"second",Choice::Rename).unwrap();assert_eq!(second_rx.try_recv().unwrap(),Choice::Rename);assert!(first_rx.try_recv().is_err());resolve(&state,"first",Choice::Cancel).unwrap();assert_eq!(first_rx.try_recv().unwrap(),Choice::Cancel);assert!(state.pending.lock().unwrap().is_empty());}
}
