#!/usr/bin/env node
// 版本号唯一来源：package.json。构建/发布前把版本同步到派生文件。
import { readFileSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const version = JSON.parse(readFileSync(path.join(rootDir, 'package.json'), 'utf8')).version;
if (!version) {
  console.error('package.json 缺少 version 字段');
  process.exit(1);
}

function syncFile(relativePath, transform) {
  const filePath = path.join(rootDir, relativePath);
  const before = readFileSync(filePath, 'utf8');
  const after = transform(before);
  if (after === before) return;
  writeFileSync(filePath, after);
  console.log(`同步版本 ${relativePath} -> ${version}`);
}

// Cargo.toml 中首个 version 属于 [package]
syncFile('src/Cargo.toml', (content) =>
  content.replace(/^version\s*=\s*"[^"]*"/m, `version = "${version}"`)
);

syncFile('src/Cargo.lock', (content) =>
  content.replace(
    /(\[\[package\]\]\r?\nname = "pinea"\r?\nversion = ")[^"]*(")/,
    `$1${version}$2`
  )
);

syncFile('package-lock.json', (content) => {
  const lock = JSON.parse(content);
  lock.version = version;
  if (lock.packages?.['']) lock.packages[''].version = version;
  return `${JSON.stringify(lock, null, 2)}\n`;
});
