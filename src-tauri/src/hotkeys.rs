use std::{ffi::c_void, str::FromStr, sync::Mutex};
use tauri::{Emitter, State};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};
use crate::sftp::{load_settings, save_settings};

type Binding = (Shortcut, &'static str);

#[derive(Default)]
pub struct HotkeyState(Mutex<Vec<Binding>>);

#[link(name = "user32")]
extern "system" {
 fn GetForegroundWindow() -> *mut c_void;
 fn GetWindowThreadProcessId(window: *mut c_void, process_id: *mut u32) -> u32;
 fn GetKeyboardLayout(thread_id: u32) -> *mut c_void;
 fn GetKeyboardLayoutList(count: i32, layouts: *mut *mut c_void) -> i32;
 fn VkKeyScanExW(ch: u16, layout: *mut c_void) -> i16;
}

// The shortcut library uses US-shaped Code names for Windows virtual keys.
// Translate through the active layout instead of assuming the physical DOM code
// has the same VK value on every keyboard (for example, Norwegian Å does not).
fn vk_code_name(vk: u8) -> Option<&'static str> {
 match vk {
  0xba => Some("Semicolon"), 0xbb => Some("Equal"), 0xbc => Some("Comma"),
  0xbd => Some("Minus"), 0xbe => Some("Period"), 0xbf => Some("Slash"),
  0xc0 => Some("Backquote"), 0xdb => Some("BracketLeft"), 0xdc => Some("Backslash"),
  0xdd => Some("BracketRight"), 0xde => Some("Quote"),
  _ => None,
 }
}

fn active_keyboard_layout() -> *mut c_void {
 unsafe {
  let window = GetForegroundWindow();
  let thread = if window.is_null() { 0 } else { GetWindowThreadProcessId(window, std::ptr::null_mut()) };
  GetKeyboardLayout(thread)
 }
}

fn shortcut_with_mapper(key: &str, map: impl FnOnce(char) -> Option<String>) -> Result<Shortcut, String> {
 let (modifiers, last) = key.rsplit_once('+').ok_or("Use Ctrl, Alt, or Shift with another key.")?;
 let mut chars = last.chars();
 let first = chars.next();
 let normalized = if first.is_some_and(|ch| !ch.is_ascii() && ch.is_alphabetic()) && chars.next().is_none() {
  let ch = first.unwrap();
  let mut lower = ch.to_lowercase();
  let lower_first = lower.next().unwrap_or(ch);
  let base = if lower.next().is_none() { lower_first } else { ch };
  let name = map(base).ok_or_else(|| format!("The key {last} is not available as a shortcut on the installed keyboard layouts."))?;
  format!("{modifiers}+{name}")
 } else {
  key.to_owned()
 };
 Shortcut::from_str(&normalized).map_err(|_| format!("Unsupported shortcut: {key}"))
}

fn resolve_shortcut(key: &str, layout: *mut c_void) -> Result<Shortcut, String> {
 shortcut_with_mapper(key, |ch| {
  let unit = u16::try_from(ch as u32).ok()?;
  let to_code = |layout| {
   let scan = unsafe { VkKeyScanExW(unit, layout) };
   if scan == -1 { return None; }
   let vk = scan as u8;
   if vk.is_ascii_alphanumeric() { Some((vk as char).to_string()) }
   else { vk_code_name(vk).map(str::to_owned) }
  };
  if let Some(code) = to_code(layout) { return Some(code); }
  // At startup another app may have focus with a different input language.
  // Look for the saved character in the other installed layouts as well.
  let count = unsafe { GetKeyboardLayoutList(0, std::ptr::null_mut()) };
  if !(1..=256).contains(&count) { return None; }
  let mut layouts = vec![std::ptr::null_mut(); count as usize];
  let found = unsafe { GetKeyboardLayoutList(count, layouts.as_mut_ptr()) }.clamp(0, count);
  layouts.into_iter().take(found as usize).find_map(to_code)
 })
}

fn bindings_with_resolver(keys: [&str; 4], mut resolve: impl FnMut(&str) -> Result<Shortcut, String>) -> Result<Vec<Binding>, String> {
 let mut bindings = Vec::new();
 for (key, kind) in keys.into_iter().zip(["region", "full", "video", "clipboard"]) {
  if key.is_empty() { continue; }
  let shortcut = resolve(key)?;
  if bindings.iter().any(|(existing, _)| *existing == shortcut) {
   return Err("Choose a different shortcut for each action.".into());
  }
  bindings.push((shortcut, kind));
 }
 Ok(bindings)
}

fn resolve_bindings(keys: [&str; 4], layout: *mut c_void) -> Result<Vec<Binding>, String> {
 bindings_with_resolver(keys, |key| resolve_shortcut(key, layout))
}

fn install(app: &tauri::AppHandle, bindings: &[Binding]) -> Result<(), String> {
 for &(shortcut, kind) in bindings {
  app.global_shortcut().on_shortcut(shortcut, move |app, _, event| {
   if event.state == ShortcutState::Pressed { let _ = app.emit_to("main", "capture-hotkey", kind); }
  }).map_err(|e| format!("Could not register {kind} shortcut: {e}"))?;
 }
 Ok(())
}

fn restore(app: &tauri::AppHandle, old: &[Binding], registered: &mut Vec<Binding>, error: String) -> String {
 let _ = app.global_shortcut().unregister_all();
 match install(app, old) {
  Ok(()) => { *registered = old.to_vec(); error }
  Err(restore_error) => {
   let _ = app.global_shortcut().unregister_all();
   registered.clear();
   format!("{error} Previous shortcuts could not be restored: {restore_error}")
  }
 }
}

#[tauri::command]
pub async fn initialize_hotkeys(app: tauri::AppHandle, state: State<'_, HotkeyState>) -> Result<(), String> {
 let mut registered = state.0.lock().map_err(|_| "Shortcut state unavailable")?;
 if !registered.is_empty() { return Ok(()); }
 let settings = load_settings()?;
 let bindings = resolve_bindings([&settings.region_hotkey, &settings.full_hotkey, &settings.video_hotkey, &settings.clipboard_hotkey], active_keyboard_layout())?;
 if let Err(error) = install(&app, &bindings) {
  let _ = app.global_shortcut().unregister_all();
  return Err(error);
 }
 *registered = bindings;
 Ok(())
}

#[tauri::command]
pub async fn set_hotkeys(app: tauri::AppHandle, state: State<'_, HotkeyState>, region: String, full: String, video: String, clipboard: String) -> Result<(), String> {
 let mut registered = state.0.lock().map_err(|_| "Shortcut state unavailable")?;
 let bindings = resolve_bindings([&region, &full, &video, &clipboard], active_keyboard_layout())?;
 let mut settings = load_settings()?;
 let old = registered.clone();
 app.global_shortcut().unregister_all().map_err(|e| e.to_string())?;
 if let Err(error) = install(&app, &bindings) { return Err(restore(&app, &old, &mut registered, error)); }
 settings.region_hotkey = region; settings.full_hotkey = full; settings.video_hotkey = video; settings.clipboard_hotkey = clipboard;
 if let Err(error) = save_settings(settings) { return Err(restore(&app, &old, &mut registered, error)); }
 *registered = bindings;
 Ok(())
}

#[cfg(test)]
mod tests {
 use super::*;
 #[test] fn international_key_uses_layout_mapping_and_keeps_modifiers() {
  let shortcut = shortcut_with_mapper("Ctrl+Shift+Å", |ch| { assert_eq!(ch, 'å'); Some("BracketRight".into()) }).unwrap();
  assert_eq!(shortcut, Shortcut::from_str("Ctrl+Shift+BracketRight").unwrap());
 }
 #[test] fn legacy_shortcuts_still_parse_and_invalid_characters_fail() {
  assert_eq!(shortcut_with_mapper("Ctrl+A", |_| panic!("ASCII shortcuts must keep their existing meaning")).unwrap(), Shortcut::from_str("Ctrl+A").unwrap());
  assert!(shortcut_with_mapper("Ctrl+Å", |_| None).unwrap_err().contains("keyboard layout"));
  assert!(shortcut_with_mapper("Ctrl+🙂", |_| None).is_err());
 }
 #[test] fn duplicate_shortcuts_are_detected_after_mapping() {
  let result = bindings_with_resolver(["Ctrl+Å", "Ctrl+BracketRight", "", ""], |key|
   shortcut_with_mapper(key, |_| Some("BracketRight".into())));
  assert!(result.unwrap_err().contains("different shortcut"));
 }
 #[test] fn installed_norwegian_layout_maps_its_letters() {
  let count = unsafe { GetKeyboardLayoutList(0, std::ptr::null_mut()) };
  if count <= 0 { return; }
  let mut layouts = vec![std::ptr::null_mut(); count as usize];
  let found = unsafe { GetKeyboardLayoutList(count, layouts.as_mut_ptr()) }.clamp(0, count);
  let layout = layouts.into_iter().take(found as usize).find(|&layout| unsafe {
   VkKeyScanExW('å' as u16, layout) as u16 == 0x00dd &&
   VkKeyScanExW('ø' as u16, layout) as u16 == 0x00c0 &&
   VkKeyScanExW('æ' as u16, layout) as u16 == 0x00de
  });
  let Some(layout) = layout else { eprintln!("Norwegian keyboard layout not installed; skipping layout-specific checks."); return; };
  for (letter, code) in [('Å', "BracketRight"), ('Ø', "Backquote"), ('Æ', "Quote")] {
   assert_eq!(resolve_shortcut(&format!("Ctrl+{letter}"), layout).unwrap(), Shortcut::from_str(&format!("Ctrl+{code}")).unwrap());
  }
  eprintln!("Verified Å, Ø, and Æ against an installed Norwegian keyboard layout.");
 }
}
