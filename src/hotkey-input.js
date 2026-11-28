// Return a displayable shortcut; Windows resolves international letters using
// the active keyboard layout when the shortcut is registered.
function shortcutFromKeyboardEvent(event) {
 if (event.key === 'Tab') return {action:'ignore'};
 if (event.key === 'Backspace' || event.key === 'Delete') return {action:'clear'};
 if (['Control','Alt','Shift','Meta'].includes(event.key)) return {action:'modifier'};
 if (event.metaKey || !(event.ctrlKey || event.altKey || event.shiftKey)) return {action:'error',message:'Use Ctrl, Alt, or Shift with another key.'};
 let key;
 if (/^F([1-9]|1[0-2])$/.test(event.code)) key = event.code;
 else if (/^\p{L}$/u.test(event.key)) {
  const upper = event.key.toUpperCase();
  key = [...upper].length === 1 && upper.toLowerCase() === event.key.toLowerCase() ? upper : event.key;
 } else if (/^Digit[0-9]$/.test(event.code)) key = event.code.slice(5);
 else return {action:'error',message:'Use a letter, number, or F1–F12.'};

 const modifiers = [];
 if (event.ctrlKey) modifiers.push('Ctrl');
 if (event.altKey) modifiers.push('Alt');
 if (event.shiftKey) modifiers.push('Shift');
 return {action:'set',value:[...modifiers,key].join('+')};
}

if (typeof module !== 'undefined') module.exports = {shortcutFromKeyboardEvent};
