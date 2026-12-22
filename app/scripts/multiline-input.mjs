// 多行输入：交互终端下由脚本自己识别 Ctrl+D，使 Windows / macOS / Linux 行为一致。
// 非交互输入（管道、重定向、CI）没有 TTY，沿用读到 EOF 的旧语义。

// 判定东亚宽字符（占 2 列），用于退格时正确擦除
const WIDE_CHAR =
  /[\u1100-\u115f\u2e80-\u303e\u3041-\u33ff\u3400-\u4dbf\u4e00-\u9fff\uac00-\ud7a3\uf900-\ufaff\ufe30-\ufe4f\uff00-\uff60\uffe0-\uffe6]/;

function displayWidth(ch) {
  if (WIDE_CHAR.test(ch)) return 2;
  if (ch >= '\u0300' && ch <= '\u036f') return 0; // 组合附加符号不占列
  return 1;
}

function isTerminal(input) {
  return Boolean(input.isTTY && typeof input.setRawMode === 'function');
}

/**
 * 读取多行文本，遇终止键（默认 Ctrl+D，Windows 同时兼容 Ctrl+Z）返回。
 * 终端下切到 raw 模式自行回显与处理退格，不依赖终端对 EOF 的实现；
 * 管道等非交互场景退化为读到流结束。
 *
 * @param {object} [options]
 * @param {string} [options.prompt] 提示语，写入 output
 * @param {NodeJS.ReadStream|object} [options.input]
 * @param {NodeJS.WriteStream|object} [options.output]
 * @param {string[]} [options.eofChars] 视为结束的控制字符
 * @returns {Promise<string>}
 */
export function readMultiline({
  prompt = '',
  input = process.stdin,
  output = process.stdout,
  eofChars,
} = {}) {
  if (prompt) output.write(prompt);

  const eof = eofChars ?? (process.platform === 'win32' ? ['\x04', '\x1a'] : ['\x04']);

  if (!isTerminal(input)) {
    // 没有 TTY 时无法切 raw 模式：部分终端（如 mintty 里的 Git Bash）会把 Ctrl+D
    // 当作普通控制字符  送进来而非关闭流，所以这里同样识别终止字符。
    return new Promise((resolve, reject) => {
      let data = '';
      let done = false;
      const onData = (chunk) => {
        for (const ch of chunk) {
          if (eof.includes(ch)) {
            done = true;
            input.removeListener('data', onData);
            input.removeListener('end', onEnd);
            input.removeListener('error', onError);
            input.pause?.();
            resolve(data);
            return;
          }
          data += ch;
        }
      };
      const onEnd = () => {
        if (!done) resolve(data);
      };
      const onError = (error) => {
        if (!done) reject(error);
      };
      input.setEncoding('utf8');
      input.on('data', onData);
      input.on('end', onEnd);
      input.on('error', onError);
      input.resume?.();
    });
  }

  return new Promise((resolve, reject) => {
    let data = '';
    let escapePending = false; // 是否正处于 ANSI 转义序列（方向键、粘贴标记等）
    let done = false;

    input.setEncoding('utf8');
    input.setRawMode(true);
    input.resume?.();

    const finish = (error) => {
      if (done) return;
      done = true;
      input.removeListener('data', onData);
      input.removeListener('error', onError);
      try {
        input.setRawMode(false);
      } catch {
        // 终端已关闭时恢复失败，忽略
      }
      input.pause?.();
      output.write('\n');
      if (error) reject(error);
      else resolve(data);
    };

    const onError = (error) => finish(error);

    const onData = (chunk) => {
      for (const ch of chunk) {
        if (escapePending) {
          if (/[A-Za-z~]/.test(ch)) escapePending = false;
          continue;
        }
        if (eof.includes(ch)) {
          finish();
          return;
        }
        if (ch === '\x03') {
          const error = new Error('已取消输入');
          error.code = 'CANCELLED';
          finish(error);
          return;
        }
        if (ch === '\x1b') {
          escapePending = true;
          continue;
        }
        if (ch === '\r') {
          data += '\n';
          output.write('\n');
          continue;
        }
        if (ch === '\n') {
          if (data.endsWith('\n')) continue; // \r\n 的第二个字节
          data += '\n';
          output.write('\n');
          continue;
        }
        if (ch === '\x7f' || ch === '\b') {
          if (!data || data.endsWith('\n')) continue;
          const last = data.slice(-1);
          data = data.slice(0, -1);
          for (let i = 0; i < displayWidth(last); i += 1) output.write('\b \b');
          continue;
        }
        if (ch === '\t') {
          data += ch;
          output.write(ch);
          continue;
        }
        if (ch < ' ') continue; // 其余控制字符忽略
        data += ch;
        output.write(ch);
      }
    };

    input.on('data', onData);
    input.on('error', onError);
  });
}
