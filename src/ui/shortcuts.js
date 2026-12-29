/* Shared keyboard shortcut table for Windows / Linux.
 *
 * macOS is handled earlier by the native NSEvent monitor in shortcuts.rs, so
 * this table is only consulted when the user is not on macOS.
 *
 * Consumers:
 *   - the shell UI (`app.js` keydown handler) invokes the returned action id
 *     locally or forwards it to Rust;
 *   - page webviews (`inject.rs` -> `KEYS_JS`) match combos in a capture-phase
 *     keydown listener and forward ids to Rust via `pinea-bridge://key`.
 * Every id matches a `handle_menu` arm in `lib.rs`.
 */
(function () {
  if (window.__qzShortcutAction) return;

  function actionFor(e) {
    if (!e || e.isComposing) return null;
    const ctrl = !!e.ctrlKey;
    const shift = !!e.shiftKey;
    const alt = !!e.altKey;
    const meta = !!e.metaKey;
    const c = e.code || '';
    const k = (e.key || '').toLowerCase();
    const code = (...xs) => xs.indexOf(c) !== -1;
    const key = (...xs) => xs.indexOf(k) !== -1;

    // F11 toggles fullscreen; F12 pops DevTools out (or docks it back).
    if (!ctrl && !alt && !meta && !shift && (code('F11') || key('f11'))) return 'toggle_fullscreen';
    if (!ctrl && !alt && !meta && !shift && (code('F12') || key('f12'))) return 'devtools_separate';

    // Ctrl+Tab / Ctrl+Shift+Tab cycle tabs.
    if (ctrl && !alt && !meta && (code('Tab') || key('tab'))) return shift ? 'prev_tab' : 'next_tab';

    if (ctrl && alt && !meta) {
      if (code('KeyI') || key('i')) return 'toggle_devtools';
      if (code('KeyJ') || key('j')) return 'show_console';
      if (code('ArrowLeft') || key('arrowleft')) return 'back';
      if (code('ArrowRight') || key('arrowright')) return 'forward';
      return null;
    }

    if (!ctrl || alt || meta) return null;

    if (shift) {
      // Ctrl+Shift+= is the '+' behind zoom in.
      if (code('Equal', 'NumpadAdd') || key('=', '+')) return 'zoom_in';
      if (code('KeyT') || key('t')) return 'reopen_closed';
      if (code('KeyN') || key('n')) return 'new_incognito';
      if (code('KeyR') || key('r')) return 'hard_reload';
      if (code('KeyF') || key('f')) return 'toggle_fullscreen';
      if (code('KeyM') || key('m')) return 'budget';
      if (code('KeyA') || key('a')) return 'ai_panel';
      if (code('BracketRight') || key('}', ']')) return 'next_tab';
      if (code('BracketLeft') || key('{', '[')) return 'prev_tab';
      return null;
    }

    if (code('KeyT') || key('t')) return 'new_tab';
    if (code('KeyW') || key('w')) return 'close_tab';
    if (code('KeyD') || key('d')) return 'bookmark';
    if (code('KeyL') || key('l')) return 'focus_address';
    if (code('KeyR') || key('r')) return 'reload';
    if (code('KeyF') || key('f')) return 'find';
    if (code('KeyB') || key('b')) return 'toggle_sidebar';
    if (code('KeyJ') || key('j')) return 'downloads';
    if (code('KeyH') || key('h')) return 'history';
    if (code('KeyK') || key('k')) return 'quick_find';
    if (code('KeyP') || key('p')) return 'print';
    if (code('BracketLeft') || key('[')) return 'back';
    if (code('BracketRight') || key(']')) return 'forward';
    if (code('Equal', 'NumpadAdd') || key('=', '+')) return 'zoom_in';
    if (code('Minus', 'NumpadSubtract') || key('-')) return 'zoom_out';
    if (code('Digit0', 'Numpad0') || key('0')) return 'zoom_reset';
    if (/^Digit[1-9]$/.test(c)) return 'tab_' + c.slice(5);
    if (/^[1-9]$/.test(k) && !c) return 'tab_' + k;
    return null;
  }

  window.__qzShortcutAction = actionFor;
})();
