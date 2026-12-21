#!/usr/bin/env node
// 版本号唯一来源：app/package.json。构建/发布前把版本同步到派生文件。
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const appDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repoRoot = path.resolve(appDir, '..');

const version = JSON.parse(readFileSync(path.join(appDir, 'package.json'), 'utf8')).version;
if (!version) {
  console.error('app/package.json 缺少 version 字段');
  process.exit(1);
}

function syncFile(relativePath, transform) {
  const filePath = path.join(repoRoot, relativePath);
  const before = readFileSync(filePath, 'utf8');
  const after = transform(before);
  if (after === before) return;
  writeFileSync(filePath, after);
  console.log(`同步版本 ${relativePath} -> ${version}`);
}

// Cargo.toml 中首个 version 属于 [package]
syncFile('app/src-tauri/Cargo.toml', (content) =>
  content.replace(/^version\s*=\s*"[^"]*"/m, `version = "${version}"`)
);

syncFile('app/src-tauri/Cargo.lock', (content) =>
  content.replace(
    /(\[\[package\]\]\r?\nname = "qizhi"\r?\nversion = ")[^"]*(")/,
    `$1${version}$2`
  )
);

syncFile('app/package-lock.json', (content) => {
  const lock = JSON.parse(content);
  lock.version = version;
  if (lock.packages?.['']) lock.packages[''].version = version;
  return `${JSON.stringify(lock, null, 2)}\n`;
});
