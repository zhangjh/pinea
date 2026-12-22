import test from 'node:test';
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { readMultiline } from '../../scripts/multiline-input.mjs';

class FakeTty extends EventEmitter {
  constructor() {
    super();
    this.isTTY = true;
    this.rawModes = [];
    this.paused = false;
  }
  setEncoding() {}
  setRawMode(value) {
    this.rawModes.push(value);
  }
  resume() {}
  pause() {
    this.paused = true;
  }
}

function fakeOutput() {
  return {
    buf: '',
    write(chunk) {
      this.buf += chunk;
      return true;
    },
  };
}

test('终端下 Ctrl+D 结束输入，并恢复 raw 模式', async () => {
  const input = new FakeTty();
  const output = fakeOutput();
  const pending = readMultiline({ prompt: 'PROMPT\n', input, output, eofChars: ['\x04'] });
  setImmediate(() => input.emit('data', '1. 产品更名\r2. 设置页\r\x04'));
  const result = await pending;
  assert.equal(result, '1. 产品更名\n2. 设置页\n');
  assert.deepEqual(input.rawModes, [true, false]);
  assert.equal(input.paused, true);
  assert.ok(output.buf.startsWith('PROMPT\n'));
  assert.ok(output.buf.includes('1. 产品更名\n2. 设置页\n'));
});

test('Ctrl+D 后同一帧的其余内容不再写入', async () => {
  const input = new FakeTty();
  const output = fakeOutput();
  const pending = readMultiline({ prompt: '', input, output, eofChars: ['\x04'] });
  setImmediate(() => input.emit('data', 'abc\x04ignored'));
  const result = await pending;
  assert.equal(result, 'abc');
});

test('Windows 兼容 Ctrl+Z 结束', async () => {
  const input = new FakeTty();
  const output = fakeOutput();
  const pending = readMultiline({ prompt: '', input, output, eofChars: ['\x04', '\x1a'] });
  setImmediate(() => input.emit('data', 'note\r\x1a'));
  const result = await pending;
  assert.equal(result, 'note\n');
  assert.deepEqual(input.rawModes, [true, false]);
});

test('退格删除末尾字符，宽字符擦除两列', async () => {
  const input = new FakeTty();
  const output = fakeOutput();
  const pending = readMultiline({ prompt: '', input, output, eofChars: ['\x04'] });
  setImmediate(() => input.emit('data', '松针ab\x7f\x7f\x7f\x04'));
  const result = await pending;
  assert.equal(result, '松');
  assert.ok(output.buf.includes('\b \b\b \b'), '宽字符退格应输出两次擦除');
});

test('行首退格只影响当前行，不跨行删除上一行', async () => {
  const input = new FakeTty();
  const output = fakeOutput();
  const pending = readMultiline({ prompt: '', input, output, eofChars: ['\x04'] });
  setImmediate(() => input.emit('data', 'a\r\x7f\x7fb\x04'));
  const result = await pending;
  assert.equal(result, 'a\nb');
});

test('忽略方向键与括号粘贴标记等 ANSI 序列', async () => {
  const input = new FakeTty();
  const output = fakeOutput();
  const pending = readMultiline({ prompt: '', input, output, eofChars: ['\x04'] });
  setImmediate(() => input.emit('data', '\x1b[200~hello\x1b[201~\x1b[A\x04'));
  const result = await pending;
  assert.equal(result, 'hello');
});

test('Ctrl+C 取消并恢复终端', async () => {
  const input = new FakeTty();
  const output = fakeOutput();
  const pending = readMultiline({ prompt: '', input, output, eofChars: ['\x04'] });
  setImmediate(() => input.emit('data', 'abc\x03'));
  await assert.rejects(pending, (err) => err.code === 'CANCELLED');
  assert.deepEqual(input.rawModes, [true, false]);
});

test('非 TTY（管道）沿用 EOF 语义且不切换 raw 模式', async () => {
  const input = new EventEmitter();
  input.isTTY = false;
  input.setEncoding = () => {};
  input.resume = () => {};
  const output = fakeOutput();
  const pending = readMultiline({ prompt: '', input, output });
  setImmediate(() => {
    input.emit('data', 'line1\r\n');
    input.emit('data', 'line2');
    input.emit('end');
  });
  const result = await pending;
  assert.equal(result, 'line1\r\nline2');
  assert.equal(output.buf, '');
});

test('非 TTY 时也能识别 Ctrl+D 终止符', async () => {
  const input = new EventEmitter();
  input.isTTY = false;
  input.setEncoding = () => {};
  input.resume = () => {};
  input.pause = () => {};
  const output = fakeOutput();
  const pending = readMultiline({ prompt: '', input, output, eofChars: ['\x04'] });
  setImmediate(() => input.emit('data', 'abc\x04rest'));
  const result = await pending;
  assert.equal(result, 'abc');
});
