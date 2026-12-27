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
  });

  test('填写并开启同步后显示自动同步与上次同步', async ({ page }) => {
    await boot(page);
    await openSettings(page);
    const card = page.locator('#s-sync-card');
    await card.locator('#sync-username').fill('alice@example.com');
    await card.locator('#sync-dav-password').fill('app-pass');
    await card.locator('#sync-master-password').fill('master-pass-1');
    await card.locator('[data-action="sync-test"]').click();
    await expect(card).toContainText('连接成功');
    await card.locator('#sync-username').fill('alice@example.com');
    await card.locator('#sync-dav-password').fill('app-pass');
    await card.locator('#sync-master-password').fill('master-pass-1');
    await card.locator('[data-action="sync-configure"]').click();
    await expect(card).toContainText('自动同步中');
    const calls = await callsOf(page, 'sync_configure');
    expect(calls.length).toBe(1);
    expect(calls[0].args.preset).toBe('jianguoyun');
    expect(calls[0].args.historyEnabled).toBe(false);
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
    await expect(card).toContainText('自动同步中');
    await card.locator('[data-action="sync-lock"]').click();
    await expect(card).toContainText('已暂停 · 需主密码重新开启');
  });
});
