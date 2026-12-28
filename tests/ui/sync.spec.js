const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, callsOf } = h;
const { makeSnapshot } = require('./fixtures');

async function openSettings(page) {
  await page.locator('[data-action="open-settings"]').click();
  await expect(page.locator('#s-sync-card')).toBeVisible();
}

test.describe('WebDAV 同步设置卡片', () => {
  test('未配置时展示预设与表单，坚果云预设填充地址', async ({ page }) => {
    await boot(page);
    await openSettings(page);
    const card = page.locator('#s-sync-card');
    await expect(card).toContainText('同步 · 未配置');
    await expect(card.locator('#sync-base-url')).toHaveValue('https://dav.jianguoyun.com/dav/');
    await card.locator('#sync-preset').selectOption('koofr');
    await expect(card.locator('#sync-base-url')).toHaveValue('https://app.koofr.net/dav/Koofr');
    await expect(card.locator('#sync-history')).toHaveValue('0');
    await expect(card).not.toContainText('长期免费');
  });

  test('测试连接后保留已填表单，开启同步后保存并回显配置', async ({ page }) => {
    await boot(page);
    await openSettings(page);
    const card = page.locator('#s-sync-card');
    await card.locator('#sync-base-url').fill('https://nas.example.com/dav/dev/');
    await card.locator('#sync-username').fill('alice@example.com');
    await card.locator('#sync-dav-password').fill('app-pass');
    await card.locator('#sync-master-password').fill('master-pass-1');
    await card.locator('[data-action="sync-test"]').click();
    await expect(card).toContainText('连接成功');
    await expect(card.locator('#sync-base-url')).toHaveValue('https://nas.example.com/dav/dev/');
    await expect(card.locator('#sync-username')).toHaveValue('alice@example.com');
    await expect(card.locator('#sync-dav-password')).toHaveValue('app-pass');
    await expect(card.locator('#sync-master-password')).toHaveValue('master-pass-1');

    await card.locator('[data-action="sync-configure"]').click();
    await expect(card).toContainText('变更自动推送');
    await expect(card.locator('#sync-base-url')).toHaveValue('https://nas.example.com/dav/dev/');
    await expect(card.locator('#sync-username')).toHaveValue('alice@example.com');
    await expect(card.locator('#sync-dav-password')).toHaveValue('');
    const calls = await callsOf(page, 'sync_configure');
    expect(calls.length).toBe(1);
    expect(calls[0].args.preset).toBe('jianguoyun');
    expect(calls[0].args.historyEnabled).toBe(false);
  });

  test('开启同步失败时保留已填表单并展示错误', async ({ page }) => {
    await boot(page);
    await openSettings(page);
    const card = page.locator('#s-sync-card');
    await card.locator('#sync-base-url').fill('https://nas.example.com/dav/dev/');
    await card.locator('#sync-username').fill('alice');
    await card.locator('#sync-dav-password').fill('app-pass');
    await card.locator('[data-action="sync-configure"]').click();
    await expect(card).toContainText('请输入主密码');
    await expect(card.locator('#sync-base-url')).toHaveValue('https://nas.example.com/dav/dev/');
    await expect(card.locator('#sync-username')).toHaveValue('alice');
    await expect(card.locator('#sync-dav-password')).toHaveValue('app-pass');
  });

  test('同步进行中展示阶段与禁用按钮，结束后回显', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      sync: {
        configured: true, unlocked: true, auto_unlock: true, preset: 'jianguoyun',
        base_url: 'https://dav.jianguoyun.com/dav/', username: 'alice',
        last_sync_at: 1767225600000,
        syncing: true, sync_phase: '拉取远端变更',
      },
    });
    await openSettings(page);
    const card = page.locator('#s-sync-card');
    await expect(card).toContainText('同步 · 同步中');
    await expect(card).toContainText('正在拉取远端变更…');
    await expect(card.locator('[data-action="sync-now"]')).toBeDisabled();
    await expect(card.locator('[data-action="sync-now"]')).toHaveText('同步中…');

    await page.evaluate(() => {
      window.__mock.state.sync.syncing = false;
      window.__mock.state.sync.sync_phase = '';
      window.__mock.state.sync.last_sync_at = Date.now();
    });
    await expect(card).toContainText('变更自动推送');
    await expect(card.locator('[data-action="sync-now"]')).toBeEnabled();
    await expect(card.locator('[data-action="sync-now"]')).toHaveText('立即同步');
  });

  test('已暂停时输主密码重新开启，暂停后清除免密', async ({ page }) => {
    await boot(page, makeSnapshot(), {
      sync: {
        configured: true, unlocked: false, auto_unlock: false, preset: 'jianguoyun',
        base_url: 'https://dav.jianguoyun.com/dav/', username: 'alice',
        last_sync_at: 1767225600000,
      },
    });
    await openSettings(page);
    const card = page.locator('#s-sync-card');
    await expect(card).toContainText('已暂停 · 需主密码重新开启');
    await card.locator('#sync-master-password').fill('master-pass-1');
    await card.locator('[data-action="sync-unlock"]').click();
    await expect(card).toContainText('变更自动推送');
    await card.locator('[data-action="sync-lock"]').click();
    await expect(card).toContainText('已暂停 · 需主密码重新开启');
  });
});
