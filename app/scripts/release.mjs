#!/usr/bin/env node
// 本地发布入口：读取 app/package.json 版本，触发 pinea-site 仓库的 release 工作流，
// 由该工作流从本仓库拉取当前提交的源码构建安装包并发布到 pinea-site 的 Releases。
import { spawnSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { readMultiline } from './multiline-input.mjs';

const appDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const repoRoot = path.resolve(appDir, '..');
const SITE_REPO = 'zhangjh/pinea-site';
const WORKFLOW = 'release.yml';

const { version } = JSON.parse(readFileSync(path.join(appDir, 'package.json'), 'utf8'));
const tag = `v${version}`;
const args = process.argv.slice(2);
const update = args.includes('-u') || args.includes('--update');

function fail(message) {
  console.error(`\n${message}\n`);
  process.exit(1);
}

function run(command, commandArgs, options = {}) {
  const result = spawnSync(command, commandArgs, {
    encoding: 'utf8',
    ...options,
  });
  if (result.error) fail(`无法执行 ${command}：${result.error.message}`);
  return result;
}

function gitOrFail(gitArgs, errorMessage) {
  const result = run('git', gitArgs, { cwd: repoRoot });
  if (result.status !== 0) {
    fail(`${errorMessage}\n${(result.stderr || result.stdout || '').trim()}`);
  }
  return result.stdout.trim();
}

function readReleaseNotes() {
  return readMultiline({
    prompt: '\n请输入 release notes（支持多行），输入完成后按 Ctrl+D 结束：\n\n',
  }).catch((error) => {
    fail(error?.code === 'CANCELLED' ? '已取消输入。' : `读取 release notes 失败：${error.message}`);
  });
}

function releaseExists(releaseTag) {
  const result = run('gh', ['api', `repos/${SITE_REPO}/releases/tags/${releaseTag}`]);
  if (result.status === 0) return true;
  const detail = `${result.stderr || ''}${result.stdout || ''}`;
  if (/HTTP 404|Not Found/i.test(detail)) return false;
  fail(`无法查询 ${SITE_REPO} 的 Release：\n${detail.trim()}`);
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

const sync = run(process.execPath, [path.join(appDir, 'scripts', 'sync-version.mjs')], {
  cwd: appDir,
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

const auth = run('gh', ['auth', 'status']);
if (auth.status !== 0) {
  fail('GitHub CLI 未登录或缺少权限。请先执行 gh auth login（token 需含 repo 与 workflow 权限）。');
}

const commit = gitOrFail(['rev-parse', 'HEAD'], '无法读取当前提交');
const exists = releaseExists(tag);
if (exists && !update) {
  fail(
    `Release ${tag} 已存在于 ${SITE_REPO}。\n如需重新发布，请添加 -u 覆盖：npm run release -- -u`
  );
}
if (!update) {
  console.log(`\n即将把当前提交 ${commit.slice(0, 7)} 发布到 ${SITE_REPO}（${tag}）。`);
} else if (exists) {
  console.log(`\n覆盖模式：将重新构建并替换 ${SITE_REPO} 中已有的 Release ${tag}。`);
} else {
  console.log(`\n覆盖模式：${SITE_REPO} 中尚无 Release ${tag}，将新建。`);
}

const notes = (await readReleaseNotes()).replace(/\r\n/g, '\n').trim();
if (!notes) {
  fail('release notes 不能为空，请重新运行并输入内容。');
}

console.log(`\n正在触发 ${SITE_REPO} 的 ${WORKFLOW} ...`);
const dispatch = run(
  'gh',
  ['workflow', 'run', WORKFLOW, '--repo', SITE_REPO, '--ref', 'master', '--json'],
  { input: JSON.stringify({ tag, ref: commit, notes }) }
);
if (dispatch.status !== 0) {
  fail(`触发发布工作流失败：\n${(dispatch.stderr || dispatch.stdout || '').trim()}`);
}

console.log(`\n已触发 ${SITE_REPO} 的发布工作流，开始构建 Windows / macOS 安装包。`);
console.log(`  源码提交: https://github.com/zhangjh/pinea/commit/${commit}`);
if (dispatch.stdout.trim()) console.log(`  本次运行: ${dispatch.stdout.trim()}`);
console.log(`  Actions: https://github.com/${SITE_REPO}/actions/workflows/${WORKFLOW}`);
console.log(`  Release: https://github.com/${SITE_REPO}/releases/tag/${tag}`);
