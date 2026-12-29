import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const src = fs.readFileSync(path.resolve(here, '../../src/ui/shortcuts.js'), 'utf8');
const sandbox = { window: {} };
vm.runInNewContext(src, sandbox);
const actionFor = sandbox.window.__qzShortcutAction;

const ev = (over = {}) => ({
  ctrlKey: false,
  shiftKey: false,
  altKey: false,
  metaKey: false,
  code: '',
  key: '',
  isComposing: false,
  ...over,
});

test('shortcuts.js 注册共享匹配函数且重复加载不覆盖', () => {
  assert.equal(typeof actionFor, 'function');
  const marker = sandbox.window.__qzShortcutAction;
  vm.runInNewContext(src, sandbox);
  assert.equal(sandbox.window.__qzShortcutAction, marker);
});

test('F11 与 Ctrl+Shift+F 切换全屏', () => {
  assert.equal(actionFor(ev({ code: 'F11', key: 'F11' })), 'toggle_fullscreen');
  assert.equal(actionFor(ev({ code: '', key: 'f11' })), 'toggle_fullscreen');
  assert.equal(actionFor(ev({ ctrlKey: true, shiftKey: true, code: 'KeyF', key: 'F' })), 'toggle_fullscreen');
  assert.equal(actionFor(ev({ ctrlKey: true, shiftKey: true, code: 'KeyF', key: 'f' })), 'toggle_fullscreen');
});

test('Ctrl+Tab 与 Ctrl+Shift+Tab 切换标签', () => {
  assert.equal(actionFor(ev({ ctrlKey: true, code: 'Tab', key: 'Tab' })), 'next_tab');
  assert.equal(actionFor(ev({ ctrlKey: true, shiftKey: true, code: 'Tab', key: 'Tab' })), 'prev_tab');
  assert.equal(actionFor(ev({ ctrlKey: true, altKey: true, code: 'Tab', key: 'Tab' })), null);
  assert.equal(actionFor(ev({ ctrlKey: true, metaKey: true, code: 'Tab', key: 'Tab' })), null);
});

test('Ctrl+Alt 组合：开发者工具、控制台、前进后退', () => {
  assert.equal(actionFor(ev({ ctrlKey: true, altKey: true, code: 'KeyI', key: 'i' })), 'toggle_devtools');
  assert.equal(actionFor(ev({ ctrlKey: true, altKey: true, code: 'KeyJ', key: 'j' })), 'show_console');
  assert.equal(actionFor(ev({ ctrlKey: true, altKey: true, code: 'ArrowLeft', key: 'ArrowLeft' })), 'back');
  assert.equal(actionFor(ev({ ctrlKey: true, altKey: true, code: 'ArrowRight', key: 'ArrowRight' })), 'forward');
  assert.equal(actionFor(ev({ ctrlKey: true, altKey: true, code: 'KeyX', key: 'x' })), null);
  assert.equal(actionFor(ev({ ctrlKey: true, altKey: true, metaKey: true, code: 'KeyI', key: 'i' })), null);
});

test('Ctrl+Shift 组合完整映射', () => {
  const combos = [
    [{ code: 'Equal', key: '=' }, 'zoom_in'],
    [{ code: 'NumpadAdd', key: '+' }, 'zoom_in'],
    [{ code: '', key: '+' }, 'zoom_in'],
    [{ code: 'KeyT', key: 't' }, 'reopen_closed'],
    [{ code: 'KeyN', key: 'n' }, 'new_incognito'],
    [{ code: 'KeyR', key: 'r' }, 'hard_reload'],
    [{ code: 'KeyM', key: 'm' }, 'budget'],
    [{ code: 'BracketRight', key: '}' }, 'next_tab'],
    [{ code: 'BracketLeft', key: '{' }, 'prev_tab'],
    [{ code: '', key: ']' }, 'next_tab'],
    [{ code: '', key: '[' }, 'prev_tab'],
    [{ code: 'KeyX', key: 'x' }, null],
  ];
  for (const [init, expected] of combos) {
    assert.equal(actionFor(ev({ ctrlKey: true, shiftKey: true, ...init })), expected, JSON.stringify(init));
  }
});

test('Ctrl 单键映射：标签、导航、面板、缩放与数字切标签', () => {
  const byCode = [
    ['KeyT', 't', 'new_tab'],
    ['KeyW', 'w', 'close_tab'],
    ['KeyD', 'd', 'bookmark'],
    ['KeyL', 'l', 'focus_address'],
    ['KeyR', 'r', 'reload'],
    ['KeyF', 'f', 'find'],
    ['KeyB', 'b', 'toggle_sidebar'],
    ['KeyJ', 'j', 'downloads'],
    ['KeyH', 'h', 'history'],
    ['KeyK', 'k', 'quick_find'],
    ['KeyP', 'p', 'print'],
    ['BracketLeft', '[', 'back'],
    ['BracketRight', ']', 'forward'],
    ['Equal', '=', 'zoom_in'],
    ['NumpadAdd', '+', 'zoom_in'],
    ['Minus', '-', 'zoom_out'],
    ['NumpadSubtract', '-', 'zoom_out'],
    ['Digit0', '0', 'zoom_reset'],
    ['Numpad0', '0', 'zoom_reset'],
    ['Digit1', '1', 'tab_1'],
    ['Digit5', '5', 'tab_5'],
    ['Digit9', '9', 'tab_9'],
  ];
  for (const [code, key, expected] of byCode) {
    assert.equal(actionFor(ev({ ctrlKey: true, code, key })), expected, `${code}/${key}`);
  }
});

test('缺少 code 时按键字符兜底匹配', () => {
  assert.equal(actionFor(ev({ ctrlKey: true, key: 't' })), 'new_tab');
  assert.equal(actionFor(ev({ ctrlKey: true, key: 'K' })), 'quick_find');
  assert.equal(actionFor(ev({ ctrlKey: true, key: '9' })), 'tab_9');
  assert.equal(actionFor(ev({ ctrlKey: true, key: '[' })), 'back');
  assert.equal(actionFor(ev({ ctrlKey: true, key: '=' })), 'zoom_in');
  assert.equal(actionFor(ev({ ctrlKey: true, key: '-' })), 'zoom_out');
});

test('编辑类按键、无修饰键与输入法组合不拦截', () => {
  for (const key of ['c', 'v', 'a', 'z', 'x', 'q', 's', 'n']) {
    assert.equal(actionFor(ev({ ctrlKey: true, code: `Key${key.toUpperCase()}`, key })), null, key);
  }
  assert.equal(actionFor(ev({ code: 'KeyT', key: 't' })), null);
  assert.equal(actionFor(ev({ metaKey: true, code: 'KeyT', key: 't' })), null);
  assert.equal(actionFor(ev({ ctrlKey: true, metaKey: true, code: 'KeyT', key: 't' })), null);
  assert.equal(actionFor(ev({ ctrlKey: true, altKey: true, code: 'KeyT', key: 't' })), null);
  assert.equal(actionFor(ev({ ctrlKey: true, code: 'KeyT', key: 't', isComposing: true })), null);
  assert.equal(actionFor(null), null);
});
