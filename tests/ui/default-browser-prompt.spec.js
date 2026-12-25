const { test, expect } = require('@playwright/test');
const h = require('./helpers');
const { boot, callsOf } = h;

test.describe('默认浏览器启动提示', () => {
  test('未设默认时在侧栏弹出提示，不铺遮罩，可直接去设置', async ({ page }) => {
    await boot(page, h.makeSnapshot(), { defaultBrowserNag: true });

    // 只占侧栏底部一条，不遮挡页面：没有遮罩层，也不是 overlay。
    const prompt = page.locator('#db-prompt');
    await expect(prompt).toBeVisible();
    await expect(page.locator('.overlay-backdrop')).toHaveCount(0);
    await expect(prompt.locator('.db-prompt-title')).toHaveText('把松针设为默认浏览器？');

    await prompt.locator('[data-action="default-prompt-set"]').click();
    await expect.poll(async () => (await callsOf(page, 'set_default_browser')).length).toBe(1);
    await expect(page.locator('#db-prompt')).toHaveCount(0);
  });

  test('选择不再提醒：提交 dismiss 并收起提示', async ({ page }) => {
    await boot(page, h.makeSnapshot(), { defaultBrowserNag: true });

    const prompt = page.locator('#db-prompt');
    await expect(prompt).toBeVisible();
    await prompt.locator('[data-action="default-prompt-dismiss"]').click();

    await expect
      .poll(async () => (await callsOf(page, 'dismiss_default_browser_nag')).length)
      .toBe(1);
    await expect(page.locator('#db-prompt')).toHaveCount(0);
  });

  test('点关闭只收起本次提示，不写不再提醒', async ({ page }) => {
    await boot(page, h.makeSnapshot(), { defaultBrowserNag: true });

    const prompt = page.locator('#db-prompt');
    await expect(prompt).toBeVisible();
    await prompt.locator('[data-action="default-prompt-close"]').click();

    await expect(page.locator('#db-prompt')).toHaveCount(0);
    expect(await callsOf(page, 'dismiss_default_browser_nag')).toEqual([]);
    expect(await callsOf(page, 'set_default_browser')).toEqual([]);
  });

  test('已经不再提醒时启动不打扰', async ({ page }) => {
    await boot(page);
    await page.waitForTimeout(1000);
    await expect(page.locator('#db-prompt')).toHaveCount(0);
    expect(await callsOf(page, 'dismiss_default_browser_nag')).toEqual([]);
  });
});
