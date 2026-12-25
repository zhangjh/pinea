#!/usr/bin/env node
// 组装 Pinea.app 并打 dmg（只能在 macOS 上运行，CI 的 macos-latest runner 用）。
//
// bundle 身份是 macOS 上能被列为默认浏览器的前提：Info.plist 的
// CFBundleIdentifier / CFBundleURLTypes 决定了 LaunchServices 是否把松针当成
// http/https 的处理程序，所以不能只打包裸二进制。
//
// 产物：dist/pinea-<tag>-macos-<arch>.dmg（内含 Pinea.app 与 /Applications 链接）。
// 没有 Developer ID 证书，用本机固定证书（或退回 ad-hoc）签名；未公证，
// 首次打开需右键「打开」放行。
import { spawnSync } from 'node:child_process';
import { chmodSync, copyFileSync, mkdirSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const rootDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const { version } = JSON.parse(readFileSync(path.join(rootDir, 'package.json'), 'utf8'));
const tag = process.env.PINEA_TAG || `v${version}`;
const arch = (process.env.RUNNER_ARCH || process.arch).toLowerCase() === 'arm64' ? 'arm64' : 'x64';

const binSrc = path.join(rootDir, 'src', 'target', 'release', 'pinea');
const distDir = path.join(rootDir, 'dist');
const stageDir = path.join(distDir, 'dmg-stage');
const appDir = path.join(stageDir, 'Pinea.app');
const contents = path.join(appDir, 'Contents');
const dmgPath = path.join(distDir, `pinea-${tag}-macos-${arch}.dmg`);

function run(cmd, args) {
  const r = spawnSync(cmd, args, { stdio: 'inherit' });
  if (r.error) throw r.error;
  if (r.status !== 0) throw new Error(`${cmd} 退出码 ${r.status}`);
}

if (process.platform !== 'darwin') {
  console.error('\npackage-macos.mjs 只能在 macOS 上运行\n');
  process.exit(1);
}

// 先同步版本并构建 release 二进制：本脚本只负责组装 .app/dmg。
// 少了这一步会直接打包 target 里可能过期的旧二进制，导致安装包缺功能。
run('node', [path.join(rootDir, 'scripts', 'sync-version.mjs')]);
run('cargo', ['build', '--release', '--manifest-path', path.join(rootDir, 'src', 'Cargo.toml')]);

rmSync(stageDir, { recursive: true, force: true });
rmSync(dmgPath, { force: true });
mkdirSync(path.join(contents, 'MacOS'), { recursive: true });
mkdirSync(path.join(contents, 'Resources'), { recursive: true });

const binDst = path.join(contents, 'MacOS', 'pinea');
copyFileSync(binSrc, binDst);
chmodSync(binDst, 0o755);
copyFileSync(
  path.join(rootDir, 'resources', 'icons', 'icon.icns'),
  path.join(contents, 'Resources', 'icon.icns')
);
writeFileSync(path.join(contents, 'PkgInfo'), 'APPL????');
writeFileSync(
  path.join(contents, 'Info.plist'),
  readFileSync(path.join(rootDir, 'src', 'Info.plist'), 'utf8').replaceAll('__VERSION__', version)
);

// 签名：优先用本项目的固定代码签名证书（Pinea Local Signing）。
//
// 为什么不是纯 ad-hoc（`--sign -`）：TCC（完全磁盘访问权限等）授权记录的是应用的
// designated requirement，ad-hoc 签名下它就是可执行文件的 cdhash，每次打包都变，
// 于是用户下次更新后开关还在、权限却失效了。用固定证书签名后要求是
// 「identifier + 证书根」，跨版本稳定，用户授权一次即可长期有效。
// 证书可用 `PINEA_CODESIGN_ID` 指定；没有证书时退回 ad-hoc（旧行为，
// 松针启动时会清掉失效授权，用户需重新添加一次）。
// CI 见 `.github/workflows/release.yml`：从 secrets 里的 p12 导入同一张证书。
const signId = process.env.PINEA_CODESIGN_ID || 'Pinea Local Signing';
// CI 会显式给出 PINEA_CODESIGN_ID：此时签名失败必须让发布失败，而不是悄悄
// 退回 ad-hoc（那样用户更新后又要重新授权一次磁盘访问）。
const signStrict = !!process.env.PINEA_CODESIGN_ID;
const ids = spawnSync('security', ['find-identity', '-v', '-p', 'codesigning'], { encoding: 'utf8' });
const hasSignId = ids.status === 0 && (ids.stdout || '').includes(`"${signId}"`);
let signedWith = hasSignId ? signId : null;
if (hasSignId) {
  const r = spawnSync('codesign', ['--force', '--sign', signId, appDir], { stdio: 'inherit' });
  if (r.status !== 0) {
    if (signStrict) throw new Error(`用「${signId}」签名失败`);
    console.warn(`  ! 用「${signId}」签名失败，退回 ad-hoc 签名（更新后需重新授予磁盘权限）`);
    signedWith = null;
  }
} else if (signStrict) {
  throw new Error(`找不到签名身份「${signId}」，请检查证书是否导入并被信任`);
}
if (!signedWith) {
  run('codesign', ['--force', '--sign', '-', appDir]);
}

// dmg 里放 app + /Applications 软链，用户拖进去即可安装。
symlinkSync('/Applications', path.join(stageDir, 'Applications'));
run('hdiutil', [
  'create',
  '-volname',
  `松针 Pinea ${version}`,
  '-srcfolder',
  stageDir,
  '-ov',
  '-format',
  'UDZO',
  dmgPath,
]);
rmSync(stageDir, { recursive: true, force: true });

console.log(`  ${path.basename(dmgPath)}`);
console.log(
  `已生成 macOS 安装包（${signedWith ? `「${signedWith}」签名` : 'ad-hoc 签名'}，未公证）；路径：` +
    path.relative(rootDir, dmgPath)
);
