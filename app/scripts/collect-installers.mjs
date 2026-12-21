#!/usr/bin/env node
// 把本地 tauri build 产出的安装包移动到仓库根目录的 package/ 成品目录。
import {
  copyFileSync,
  existsSync,
  mkdirSync,
  readdirSync,
  renameSync,
  unlinkSync,
} from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const appDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repoRoot = path.resolve(appDir, '..');

const mode = process.argv[2] === 'debug' ? 'debug' : 'release';
const bundleDir = path.join(appDir, 'src-tauri', 'target', mode, 'bundle');
const destDir = path.join(repoRoot, 'package');

const INSTALLER_PATTERNS = [/\.msi$/i, /\.dmg$/i, /-setup\.exe$/i];

function findInstallers(dir) {
  const found = [];
  for (const entry of readdirSync(dir, { withFileTypes: true })) {
    const fullPath = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      found.push(...findInstallers(fullPath));
    } else if (INSTALLER_PATTERNS.some((pattern) => pattern.test(entry.name))) {
      found.push(fullPath);
    }
  }
  return found;
}

function moveFile(from, to) {
  if (existsSync(to)) unlinkSync(to);
  try {
    renameSync(from, to);
  } catch {
    copyFileSync(from, to);
    unlinkSync(from);
  }
}

if (!existsSync(bundleDir)) {
  console.log(`未找到安装包目录：${path.relative(repoRoot, bundleDir)}`);
  process.exit(0);
}

const installers = findInstallers(bundleDir);
if (installers.length === 0) {
  console.log(`未找到安装包文件：${path.relative(repoRoot, bundleDir)}`);
  process.exit(0);
}

mkdirSync(destDir, { recursive: true });

for (const file of installers) {
  const ext = path.extname(file);
  const baseName = path.basename(file, ext);
  const outputName = mode === 'debug' ? `${baseName}-debug${ext}` : path.basename(file);
  moveFile(file, path.join(destDir, outputName));
  console.log(`  ${outputName}`);
}

console.log(`已移动 ${installers.length} 个安装包到 ${path.relative(repoRoot, destDir)}/`);
