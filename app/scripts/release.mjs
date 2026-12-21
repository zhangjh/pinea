#!/usr/bin/env node
// 本地发布入口：读取 app/package.json 版本，创建 annotated tag 并推送，触发 GitHub Actions 构建。
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const appDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repoRoot = path.resolve(appDir, '..');

const { version } = JSON.parse(readFileSync(path.join(appDir, 'package.json'), 'utf8'));
const tag = `v${version}`;
const args = process.argv.slice(2);
const update = args.includes('-u') || args.includes('--update');

function fail(message) {
  console.error(`\n${message}\n`);
  process.exit(1);
}

function git(args) {
  const result = spawnSync('git', args, { cwd: repoRoot, encoding: 'utf8' });
  if (result.error) fail(`无法执行 git：${result.error.message}`);
  return result;
}

function gitOrFail(args, errorMessage) {
  const result = git(args);
  if (result.status !== 0) {
    fail(`${errorMessage}\n${(result.stderr || result.stdout || '').trim()}`);
  }
  return result.stdout.trim();
}

function readReleaseNotes() {
  const hint =
    process.platform === 'win32'
      ? 'Ctrl+Z 后回车（Windows 终端）/ Ctrl+D（macOS、Linux、Git Bash）'
      : 'Ctrl+D';
  process.stdout.write(`\n请输入 release notes（支持多行），输入完成后按 ${hint} 结束：\n\n`);
  return new Promise((resolve, reject) => {
    let data = '';
    process.stdin.setEncoding('utf8');
    process.stdin.on('data', (chunk) => {
      data += chunk;
    });
    process.stdin.on('end', () => resolve(data));
    process.stdin.on('error', reject);
  });
}

if (!/^\d+\.\d+\.\d+(?:-[0-9A-Za-z.-]+)?(?:\+[0-9A-Za-z.-]+)?$/.test(version)) {
  fail(`app/package.json 中的版本号不合法：${version}`);
}

if (gitOrFail(['rev-parse', '--is-inside-work-tree'], '当前目录不在 git 仓库中') !== 'true') {
  fail('当前目录不在 git 仓库中');
}

const dirty = gitOrFail(
  ['status', '--porcelain', '--untracked-files=no'],
  '无法读取 git 工作区状态'
);
if (dirty) {
  fail(`工作区有未提交的已跟踪文件改动，请先提交后再发布：\n\n${dirty}`);
}

const sync = spawnSync(process.execPath, [path.join(appDir, 'scripts', 'sync-version.mjs')], {
  cwd: appDir,
  encoding: 'utf8',
});
if (sync.stdout?.trim()) console.log(sync.stdout.trim());
if (sync.status !== 0) {
  fail(`版本同步失败：\n${(sync.stderr || sync.stdout || '').trim()}`);
}

const dirtyAfterSync = gitOrFail(
  ['status', '--porcelain', '--untracked-files=no'],
  '无法读取 git 工作区状态'
);
if (dirtyAfterSync) {
  fail(`版本同步脚本更新了派生文件，请提交后再发布：\n\n${dirtyAfterSync}`);
}

const localTagExists = git(['rev-parse', '-q', '--verify', `refs/tags/${tag}`]).status === 0;
const remoteTag = git(['ls-remote', '--exit-code', '--tags', 'origin', `refs/tags/${tag}`]);
if (remoteTag.status !== 0 && remoteTag.status !== 2) {
  fail(`无法检查远程 tag：\n${(remoteTag.stderr || remoteTag.stdout || '').trim()}`);
}
const remoteTagExists = remoteTag.status === 0;

if (!update) {
  if (localTagExists) {
    fail(
      `本地已存在 tag ${tag}。\n如需重新发布，请添加 -u 覆盖：npm run release -- -u\n或手动删除：git tag -d ${tag}`
    );
  }
  if (remoteTagExists) {
    fail(
      `远程已存在 tag ${tag}。\n如需重新发布，请添加 -u 覆盖：npm run release -- -u\n或手动删除：git push origin :refs/tags/${tag}`
    );
  }
} else {
  console.log(`\n覆盖模式：将把 ${tag} 移动到当前提交并强制推送。`);
}

const notes = (await readReleaseNotes()).replace(/\r\n/g, '\n').trim();
if (!notes) {
  fail('release notes 不能为空，请重新运行并输入内容。');
}

const tagResult = spawnSync('git', ['tag', ...(update ? ['-f'] : []), '-a', tag, '-F', '-'], {
  cwd: repoRoot,
  input: `${notes}\n`,
  encoding: 'utf8',
});
if (tagResult.status !== 0) {
  fail(`创建 tag ${tag} 失败：\n${(tagResult.stderr || tagResult.stdout || '').trim()}`);
}

console.log(`\n正在${update ? '强制' : ''}推送 ${tag} 到 origin ...`);
const push = spawnSync(
  'git',
  update
    ? ['push', '--force', 'origin', `refs/tags/${tag}`]
    : ['push', 'origin', `refs/tags/${tag}`],
  {
    cwd: repoRoot,
    stdio: 'inherit',
  }
);
if (push.status !== 0) {
  if (update) {
    fail(
      `强制推送 tag 失败。本地 ${tag} 已指向当前提交，远程可能仍为旧版本。\n修复后重新执行：git push --force origin refs/tags/${tag}`
    );
  }
  spawnSync('git', ['tag', '-d', tag], { cwd: repoRoot, stdio: 'ignore' });
  fail(`推送 tag 失败，已删除本地 tag ${tag}。请检查网络与仓库权限后重试。`);
}

const remoteUrl = git(['remote', 'get-url', 'origin']);
const match =
  remoteUrl.status === 0
    ? remoteUrl.stdout.trim().match(/github\.com[:/]([^/]+)\/([^/]+?)(?:\.git)?$/)
    : null;

console.log(`\n已${update ? '覆盖' : '推送'} tag ${tag}，GitHub Actions 开始构建 Windows / macOS 安装包。`);
if (match) {
  console.log(`  Actions: https://github.com/${match[1]}/${match[2]}/actions/workflows/release.yml`);
  console.log(`  Release: https://github.com/${match[1]}/${match[2]}/releases/tag/${tag}`);
} else {
  console.log('  请在仓库 Actions 页面查看 release 工作流进度。');
}
