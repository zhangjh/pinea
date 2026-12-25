#!/usr/bin/env node
// 组装 Linux 分发包（在 ubuntu runner 或任意 Linux 机器上运行）。
//
// Linux 上的"浏览器身份"来自用户级 `~/.local/share/applications/pinea.desktop`
// 里的 `x-scheme-handler/http(s)`，所以分发包除了可执行文件还要带入口文件与
// 安装脚本（用户级安装，不需要 root）。
//
// 产物：dist/pinea-<tag>-linux-<arch>.tar.gz
import { copyFileSync, chmodSync, mkdirSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { version } = JSON.parse(readFileSync(path.join(rootDir, 'package.json'), 'utf8'));
const tag = process.env.PINEA_TAG || `v${version}`;
const arch = (process.env.RUNNER_ARCH || process.arch).toLowerCase() === 'arm64' ? 'arm64' : 'x64';

const binSrc = path.join(rootDir, 'src', 'target', 'release', 'pinea');
const distDir = path.join(rootDir, 'dist');
const stageDir = path.join(distDir, 'linux-stage');
const tarball = path.join(distDir, `pinea-${tag}-linux-${arch}.tar.gz`);

function fail(message) {
  console.error(`\n${message}\n`);
  process.exit(1);
}

if (process.platform !== 'linux') {
  fail('package-linux.mjs 只能在 Linux 上运行');
}

const desktopEntry = `[Desktop Entry]
Type=Application
Version=1.5
Name=松针 Pinea
GenericName=Web Browser
Comment=轻量、AI 原生的桌面浏览器
Exec=pinea %u
Icon=pinea
Terminal=false
StartupNotify=true
StartupWMClass=pinea
Categories=Network;WebBrowser;
MimeType=text/html;application/xhtml+xml;x-scheme-handler/http;x-scheme-handler/https;
`;

const installScript = `#!/bin/sh
# 松针 Pinea 安装脚本：装到当前用户目录，不需要 root。
# 用法：./install.sh [安装目录]（默认 ~/.local/bin）
set -e
here="$(cd "$(dirname "$0")" && pwd)"
bin_dir="\${1:-\${XDG_BIN_HOME:-$HOME/.local/bin}}"
data_dir="\${XDG_DATA_HOME:-$HOME/.local/share}"

mkdir -p "$bin_dir" "$data_dir/applications" "$data_dir/icons/hicolor/256x256/apps"
install -m755 "$here/pinea" "$bin_dir/pinea"
install -m644 "$here/pinea.png" "$data_dir/icons/hicolor/256x256/apps/pinea.png"
# 入口文件里的 Exec 指向真实安装路径，桌面环境才能拉起松针打开链接。
sed "s|^Exec=.*|Exec=$bin_dir/pinea %u|" "$here/pinea.desktop" > "$data_dir/applications/pinea.desktop"

update-desktop-database "$data_dir/applications" 2>/dev/null || true
echo "已安装到 $bin_dir/pinea"
echo "打开松针，在「设置 → 默认浏览器」里点「设为默认」即可接收其他应用的链接。"
`;

// 先同步版本并构建 release 二进制：本脚本只负责组装 tar.gz。
// 少了这一步会直接打包 target 里可能过期的旧二进制，导致安装包缺功能。
const sync = spawnSync('node', [path.join(rootDir, 'scripts', 'sync-version.mjs')], {
  stdio: 'inherit',
});
if (sync.error || sync.status !== 0) fail('版本同步失败');
const build = spawnSync(
  'cargo',
  ['build', '--release', '--manifest-path', path.join(rootDir, 'src', 'Cargo.toml')],
  { stdio: 'inherit' }
);
if (build.error || build.status !== 0) fail('cargo build --release 失败');

rmSync(stageDir, { recursive: true, force: true });
rmSync(tarball, { force: true });
mkdirSync(stageDir, { recursive: true });

copyFileSync(binSrc, path.join(stageDir, 'pinea'));
chmodSync(path.join(stageDir, 'pinea'), 0o755);
copyFileSync(
  path.join(rootDir, 'resources', 'icons', '128x128@2x.png'),
  path.join(stageDir, 'pinea.png')
);
writeFileSync(path.join(stageDir, 'pinea.desktop'), desktopEntry);
writeFileSync(path.join(stageDir, 'install.sh'), installScript);
chmodSync(path.join(stageDir, 'install.sh'), 0o755);

const tar = spawnSync('tar', ['-czf', tarball, '-C', stageDir, '.'], { stdio: 'inherit' });
if (tar.status !== 0) fail('tar 打包失败');
rmSync(stageDir, { recursive: true, force: true });

console.log(`  ${path.basename(tarball)}`);
console.log('已生成 Linux 安装包（tar.gz，内含 install.sh）');
