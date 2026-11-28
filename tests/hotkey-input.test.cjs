const {test} = require('node:test');
const assert = require('node:assert/strict');
const {shortcutFromKeyboardEvent} = require('../src/hotkey-input.js');

function event(key, code, modifiers = {}) {
 return {key,code,ctrlKey:false,altKey:false,shiftKey:false,metaKey:false,...modifiers};
}

test('records international letters and preserves modifiers', () => {
 for (const [letter,code] of [['å','BracketLeft'],['ø','Semicolon'],['æ','Quote']]) {
  assert.equal(shortcutFromKeyboardEvent(event(letter,code,{ctrlKey:true})).value, `Ctrl+${letter.toUpperCase()}`);
 }
 assert.equal(shortcutFromKeyboardEvent(event('Å','BracketLeft',{ctrlKey:true,shiftKey:true})).value,'Ctrl+Shift+Å');
});

test('records the character from the active layout instead of the US key position', () => {
 assert.equal(shortcutFromKeyboardEvent(event('z','KeyY',{altKey:true})).value,'Alt+Z');
 assert.equal(shortcutFromKeyboardEvent(event('!','Digit1',{ctrlKey:true,shiftKey:true})).value,'Ctrl+Shift+1');
 assert.equal(shortcutFromKeyboardEvent(event('F12','F12',{ctrlKey:true})).value,'Ctrl+F12');
});

test('handles editing and rejects unmodified or dead keys', () => {
 assert.equal(shortcutFromKeyboardEvent(event('Tab','Tab')).action,'ignore');
 assert.equal(shortcutFromKeyboardEvent(event('Backspace','Backspace')).action,'clear');
 assert.equal(shortcutFromKeyboardEvent(event('Control','ControlLeft',{ctrlKey:true})).action,'modifier');
 assert.equal(shortcutFromKeyboardEvent(event('å','BracketLeft')).action,'error');
 assert.equal(shortcutFromKeyboardEvent(event('Dead','BracketRight',{ctrlKey:true})).action,'error');
 assert.equal(shortcutFromKeyboardEvent(event('å','BracketLeft',{ctrlKey:true,altKey:true,getModifierState:()=>true})).value,'Ctrl+Alt+Å');
});
