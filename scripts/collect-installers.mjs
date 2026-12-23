#!/usr/bin/env node
// 把 cargo build 的产物复制到仓库根目录的 package/ 成品目录。
//
// `cargo build` 只产出可执行文件（Windows: pinea.exe；macOS/Linux: pinea）。
// 安装包（NSIS / DMG）、签名与公证流水线尚未实现，此脚本目前仅收集裸可执行文件。
import { copyFileSync, existsSync, mkdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const mode = process.argv[2] === 'debug' ? 'debug' : 'release';
const targetDir = path.join(rootDir, 'src', 'target', mode);
const destDir = path.join(rootDir, 'package');

const binName = process.platform === 'win32' ? 'pinea.exe' : 'pinea';
const src = path.join(targetDir, binName);
if (!existsSync(src)) {
  console.log(`未找到构建产物：${path.relative(rootDir, src)}`);
  process.exit(0);
}

mkdirSync(destDir, { recursive: true });
const ext = path.extname(binName);
const outName = mode === 'debug' ? `pinea-debug${ext}` : binName;
copyFileSync(src, path.join(destDir, outName));
console.log(`  ${outName}`);
console.log(`已复制可执行文件到 ${path.relative(rootDir, destDir)}/`);
